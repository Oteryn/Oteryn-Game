//! Crystal 201189f Threatened Dreams conversation decisions, consumed by the NPC caller.
use super::mechanic_tables::{self, Key, List, leaked, leaked_rows};
use serde::Deserialize;
use std::collections::BTreeMap;

use crate::quest::mechanic_facts::facts;

pub(super) mod dialogue;

facts!(
    "../../../../../content/quests/mechanic-facts/threatened-dreams.json",
    LIGHT_PREFIX: str = light_prefix,
    QUEST: str = quest,
    pub ALKESTIOS: str = alkestios,
    pub KROAZUR_ENTRY: str = kroazur_entry,
    pub ANIMALS: str = animals,
    pub QUESTLINE: str = questline,
    BASE: str = base,
    COUPLE: str = couple,
    COUPLE_PROGRESS: str = couple_progress,
    NIGHTMARE: str = nightmare,
    pub NIGHTMARE_REPORT: str = nightmare_report,
    pub NIGHTMARE_KILL_COUNTS: [str; 2] = nightmare_kill_counts,
    KROAZUR_KILL: str = kroazur_kill,
    FAIRIES: str = fairies,
    MOON_MIRROR: str = moon_mirror,
    PLAY_LAKE_PANPIPES: str = play_lake_panpipes,
    PANPIPES: str = panpipes,
    FAIRY_RELEASE: str = fairy_release,
    NPC_TIRED_TREE: str = npc_tired_tree,
    ALKESTIOS_ACCESS: str = alkestios_access,
    ALKESTIOS_START: str = alkestios_start,
    ALKESTIOS_REAL_ANIMALS: str = alkestios_real_animals,
    NPC_IKASSIS: str = npc_ikassis,
    IKASSIS_SWAN: str = ikassis_swan,
    NPC_GHOSTLY_WOLF: str = npc_ghostly_wolf,
    WOLF_PEACE: str = wolf_peace,
    WOLF_SEARCH: str = wolf_search,
    NPC_A_SWAN: str = npc_a_swan,
    SWAN_SEARCH: str = swan_search,
    NPC_CHIEF_GRARKHAROK: str = npc_chief_grarkharok,
    NPC_AURITA: str = npc_aurita,
    EMPTY_STARLIGHT_VIAL: str = empty_starlight_vial,
    AURITA_START: str = aurita_start,
    NPC_TAEGEN: str = npc_taegen,
    HERB_REQUEST: u16 = herb_request,
    TAEGEN_START: str = taegen_start,
    NPC_VALINDARA: str = npc_valindara,
    CLOAK_PENDING: str = cloak_pending,
    CLOAK_PHASE: str = cloak_phase,
    BARRIER_RESTORED: i64 = barrier_restored,
    CLOAK_OFFER: str = cloak_offer,
    TREE_START: str = tree_start,
    NPC_GRUMPY_STONE: str = npc_grumpy_stone,
    STONE_START: str = stone_start,
    NPC_MAELYRRA: str = npc_maelyrra,
    MAELYRRA_START: str = maelyrra_start,
    MAELYRRA_FAIRIES: str = maelyrra_fairies,
    MAELYRRA_FAIRIES_REPORT: str = maelyrra_fairies_report,
    MAELYRRA_VESSELS: str = maelyrra_vessels,
    MAELYRRA_GATHER_LIGHTS: str = maelyrra_gather_lights,
    NPC_DANCING_FAIRY: str = npc_dancing_fairy,
    FAIRY_SPELL: str = fairy_spell,
    NPC_TOOTH_FAIRY: str = npc_tooth_fairy,
    TOOTH_COLLECTION_OFFER: str = tooth_collection_offer,
    POACHER_CHEST_TRACK: str = poacher_chest_track,
    TIRED_TREE_TRACK: str = tired_tree_track,
    TOOTH_FAIRY_TRACK: str = tooth_fairy_track,
    GRUMPY_STONE_TRACK: str = grumpy_stone_track,
    STONE_TRACK: str = stone_track,
    TEETH_COLLECTION_TRACK: str = teeth_collection_track,
    TOOL_COUNT: u16 = tool_count,
    FAIRY_APPEARANCE: u16 = fairy_appearance,
    FAIRY_ORDINAL: u8 = fairy_ordinal,
    FAIRY_EFFECT: u16 = fairy_effect,
    KROAZUR_TARGET: i64 = kroazur_target,
    NIGHTMARE_TARGET: i128 = nightmare_target,
    LAST_CHARGE: i64 = last_charge,
    MULTIPLE_CHARGES: i64 = multiple_charges,
    FULL_CHARGE: i64 = full_charge,
    FAIRY_NUMBERS: [str; 5] = fairy_numbers,
    POACHER: i64 = poacher,
    POACHER_REPORT: i64 = poacher_report,
    REAL_ANIMALS: i64 = real_animals,
    TALISMAN: i64 = talisman,
    WOLF_OFFER: i64 = wolf_offer,
    WHELP: i64 = whelp,
    WOLF_PEACE_STAGE: i64 = wolf_peace_stage,
    SWAN_OFFER: i64 = swan_offer,
    CLOAK: i64 = cloak,
    FEATHERS: i64 = feathers,
    ACCESS_STAGE: i64 = access_stage,
    COUPLE_STARTED: i64 = couple_started,
    COUPLE_ITEM: i64 = couple_item,
    SUN_CATCHER: i64 = sun_catcher,
    STARLIGHT_VIAL: i64 = starlight_vial,
    HUNT: i64 = hunt,
    HUNT_REPORTED: i64 = hunt_reported,
    FAIRY_HUNT: i64 = fairy_hunt,
    FAIRIES_REPORTED: i64 = fairies_reported,
    VESSELS: i64 = vessels,
    GATHER_LIGHTS: i64 = gather_lights,
    LIGHTS_GATHERED: i64 = lights_gathered,
    FLAG_SET: i64 = flag_set,
    TASK_STARTED: i64 = task_started,
    TASK_FINISHED: i64 = task_finished,
    STONES: usize = stones,
    FAIRY_TARGET: i64 = fairy_target,
);

/// A light of the three vessels: the empty and the filled one, and what fills the empty one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LightVessel {
    #[serde(deserialize_with = "leaked")]
    light: Key,
    #[serde(deserialize_with = "leaked")]
    pub(super) empty: Key,
    #[serde(deserialize_with = "leaked")]
    pub(super) filled: Key,
    night: bool,
    cue: u16,
    #[serde(deserialize_with = "leaked_rows")]
    pub(super) fillings: &'static [LightFilling],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LightFilling {
    #[serde(deserialize_with = "leaked")]
    pub(super) callback: Key,
    #[serde(deserialize_with = "leaked")]
    pub(super) replacement: Key,
}

fn light_vessel(callback_key: &str) -> Option<&'static LightVessel> {
    let light = callback_key.strip_prefix(LIGHT_PREFIX)?.split_once('-')?.0;
    mechanic_tables::get()
        .light_vessels
        .iter()
        .find(|vessel| vessel.light == light)
}

pub fn light_needs_night(callback: &super::world_callbacks::Callback) -> Option<bool> {
    if callback.quest != QUEST || !callback.requires_world_admission {
        return None;
    }
    let vessel = light_vessel(&callback.key)?;
    let item = callback.item_on_target.as_ref()?.item.as_str();
    (item == vessel.empty || item == vessel.filled).then_some(vessel.night)
}

pub fn is_light_use(callback: &super::world_callbacks::Callback) -> bool {
    light_needs_night(callback).is_some()
}

pub fn npcs() -> &'static [&'static str] {
    mechanic_tables::get().list(List::ThreatenedDreamsNpcs)
}

/// Crystal music.lua:50–61 retains the played panpipes while awarding the notes.
pub(super) fn retains_panpipes(callback: &super::world_callbacks::Callback) -> bool {
    callback.key == PLAY_LAKE_PANPIPES
        && callback.quest == QUEST
        && callback.item_on_target.as_ref().is_some_and(|tool| {
            tool.item == PANPIPES
                && tool.count == TOOL_COUNT
                && tool.reusable
                && tool.selected_instance
                && tool.replacement.is_none()
                && tool.target_replacement.is_none()
                && !tool.target_remove
                && tool.alternatives.is_empty()
                && tool.ingredients.is_empty()
        })
}

/// Crystal's three vessels fill only from their own World gathering areas.
pub(super) fn fills_light_vessel(callback: &super::world_callbacks::Callback) -> bool {
    let Some(tool) = &callback.item_on_target else {
        return false;
    };
    let Some((vessel, filling)) = mechanic_tables::get()
        .light_vessels
        .iter()
        .flat_map(|vessel| vessel.fillings.iter().map(move |filling| (vessel, filling)))
        .find(|(_, filling)| filling.callback == callback.key)
    else {
        return false;
    };
    callback.quest == QUEST
        && tool.item == vessel.empty
        && tool.replacement.as_deref() == Some(filling.replacement)
        && tool.count == TOOL_COUNT
        && tool.selected_instance
        && !tool.reusable
        && tool.target_replacement.is_none()
        && !tool.target_remove
        && tool.alternatives.is_empty()
        && tool.ingredients.is_empty()
}

/// The source reports a previously released fairy without changing its state.
pub(super) fn repeats_fairy_release(callback: &super::world_callbacks::Callback) -> bool {
    use super::world_callbacks::CallbackEffects;
    let Some(number) = callback
        .key
        .strip_prefix(FAIRY_RELEASE)
        .and_then(|suffix| suffix.strip_suffix("-repeat"))
    else {
        return false;
    };
    FAIRY_NUMBERS.contains(&number)
        && callback.quest == QUEST
        && !callback.requires_world_admission
        && callback.success_message.is_some()
        && callback
            .selector
            .native
            .as_ref()
            .zip(callback.effects.magic.as_ref())
            .is_some_and(|(native, magic)| {
                native.appearance == FAIRY_APPEARANCE
                    && native.ordinal == FAIRY_ORDINAL
                    && magic.position == Some(native.position)
                    && magic.effect == FAIRY_EFFECT
            })
        && callback.effects
            == CallbackEffects {
                magic: callback.effects.magic.clone(),
                ..CallbackEffects::default()
            }
            .into()
}

/// Applying stored light produces its source effect at the acting player.
pub(super) fn light_charge_cue(callback: &super::world_callbacks::Callback, cue: u16) -> bool {
    use super::reward_callbacks::{StateCondition, StateMutation};
    let Some(vessel) = light_vessel(&callback.key) else {
        return false;
    };
    let Some(tool) = &callback.item_on_target else {
        return false;
    };
    let mut operations = callback.operations();
    callback.quest == QUEST
        && callback.requires_world_admission
        && callback.selector.native.is_some()
        && tool.selected_instance
        && tool.item == vessel.filled
        && cue == vessel.cue
        && matches!((operations.next(), operations.next()), (Some(operation), None)
            if matches!(operation.from, StateCondition::Between { minimum: LAST_CHARGE, maximum: LAST_CHARGE }
                | StateCondition::Between { minimum: MULTIPLE_CHARGES, maximum: FULL_CHARGE })
                && operation.effect == (StateMutation::Add { value: dialogue::CHARGE_DELTA }))
}

/// Crystal maelyrra.lua:94–100 sums the two species and requires Kroazur separately.
pub fn nightmare_report_ready(tracks: &BTreeMap<String, i64>) -> bool {
    let observed = |key: &str| tracks.get(key).copied().unwrap_or_default();
    observed(KROAZUR_KILL) >= KROAZUR_TARGET
        && NIGHTMARE_KILL_COUNTS
            .iter()
            .map(|track| i128::from(observed(track)))
            .sum::<i128>()
            >= NIGHTMARE_TARGET
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Topic {
    pub npc: &'static str,
    pub step: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub topic: Option<Topic>,
    pub branches: Vec<u16>,
    pub transition: Option<&'static str>,
}

#[must_use]
pub fn choose(
    npc: &str,
    text: &str,
    topic: Option<Topic>,
    tracks: &BTreeMap<String, i64>,
) -> Option<Choice> {
    let npc = *npcs().iter().find(|key| **key == npc)?;
    // Source npc_handler.lua:446-451 consumes registered KeywordHandler/Focus
    // messages before this default callback. Captured lore remains source-only:
    // interception must preserve the old topic and cannot manufacture a writer.
    // Global spoiler revision 1202454 uses "map" to request the Tired Tree mission.
    let tree_map = npc == NPC_TIRED_TREE && text.trim().eq_ignore_ascii_case(dialogue::WORD_MAP);
    if (!tree_map && keyword_handler_intercepts(npc, text)?)
        || super::quests_2_focus::intercepts(text)
    {
        return None;
    }
    let topic = topic.filter(|current| current.npc == npc);
    let unset = mechanic_tables::get().list(List::ThreatenedDreamsUnset);
    let value = |key: &str| {
        tracks.get(key).copied().unwrap_or_else(|| {
            // Only new source declarations use -1. Historical qualified initial values are
            // preserved; no stored zero is migrated. Crystal player.cpp:1341-1349.
            if unset.contains(&key) { -1 } else { 0 }
        })
    };
    let animals = value(ANIMALS);
    let couple = value(COUPLE);
    let at = |step| topic == Some(Topic { npc, step });
    let answer = |line, step, transition| Choice {
        topic: (step != 0).then_some(Topic { npc, step }),
        branches: vec![line],
        transition,
    };
    match npc {
        ALKESTIOS => {
            // npc/alkestios.lua:61-111, including source elseif precedence.
            if contains(text, dialogue::WORD_MISSION) {
                return match animals {
                    // Global spoiler revision 1202454 opens the offer with "mission".
                    ..POACHER if text.trim().eq_ignore_ascii_case(dialogue::WORD_MISSION) => {
                        Some(answer(
                            dialogue::ALKESTIOS_OFFER,
                            dialogue::ALKESTIOS_OFFER_TOPIC,
                            None,
                        ))
                    }
                    POACHER if value(&format!("{BASE}{POACHER_CHEST_TRACK}")) == FLAG_SET => Some(
                        answer(dialogue::ALKESTIOS_BOOK, topic.map_or(0, |t| t.step), None),
                    ),
                    POACHER_REPORT => Some(answer(
                        dialogue::ALKESTIOS_REPORT,
                        topic.map_or(0, |t| t.step),
                        None,
                    )),
                    REAL_ANIMALS => Some(answer(
                        dialogue::ALKESTIOS_REAL,
                        dialogue::ALKESTIOS_REAL_TOPIC,
                        None,
                    )),
                    ACCESS_STAGE => Some(answer(
                        dialogue::ALKESTIOS_ACCESS,
                        topic.map_or(0, |t| t.step),
                        Some(ALKESTIOS_ACCESS),
                    )),
                    _ => None,
                };
            }
            if contains(text, dialogue::WORD_HELP) && animals < POACHER {
                return Some(answer(
                    dialogue::ALKESTIOS_OFFER,
                    dialogue::ALKESTIOS_OFFER_TOPIC,
                    None,
                ));
            }
            if contains(text, dialogue::WORD_YES) {
                if at(dialogue::ALKESTIOS_OFFER_TOPIC) {
                    return Some(if value(QUESTLINE) == FLAG_SET {
                        answer(dialogue::ALKESTIOS_REPEAT, 0, None)
                    } else {
                        answer(dialogue::ALKESTIOS_ACCEPT, 0, Some(ALKESTIOS_START))
                    });
                }
                if at(dialogue::ALKESTIOS_REAL_TOPIC) {
                    return Some(answer(
                        dialogue::ALKESTIOS_HELP,
                        0,
                        Some(ALKESTIOS_REAL_ANIMALS),
                    ));
                }
            } else if contains(text, dialogue::WORD_NO) {
                return Some(answer(dialogue::ALKESTIOS_DECLINE, 0, None));
            }
        }
        NPC_IKASSIS => {
            // npc/ikassis.lua:61-89. Topic1 yes also grants a talisman; the
            // inventory owner handles it, never this state-only path.
            if contains(text, dialogue::WORD_MISSION) {
                return Some(match animals {
                    TALISMAN => {
                        answer(dialogue::IKASSIS_OFFER, dialogue::IKASSIS_OFFER_TOPIC, None)
                    }
                    WOLF_PEACE_STAGE => answer(dialogue::IKASSIS_SWAN, 0, Some(IKASSIS_SWAN)),
                    _ => answer(dialogue::IKASSIS_WAIT, 0, None),
                });
            }
            if !contains(text, dialogue::WORD_YES) && contains(text, dialogue::WORD_NO) {
                return Some(answer(dialogue::IKASSIS_DECLINE, 0, None));
            }
        }
        NPC_GHOSTLY_WOLF => {
            // Global spoiler revision 1202454 reports the laid fur with "whelp".
            if contains(text, dialogue::WORD_MISSION)
                || (animals >= WHELP && contains(text, dialogue::WORD_WHELP))
            {
                return Some(match animals {
                    WOLF_OFFER => answer(
                        dialogue::GHOSTLY_WOLF_OFFER,
                        dialogue::GHOSTLY_WOLF_OFFER_TOPIC,
                        None,
                    ),
                    WHELP => answer(dialogue::GHOSTLY_WOLF_PEACE, 0, Some(WOLF_PEACE)),
                    WOLF_PEACE_STAGE.. => answer(dialogue::GHOSTLY_WOLF_FINISHED, 0, None),
                    _ => answer(dialogue::GHOSTLY_WOLF_WAIT, 0, None),
                });
            }
            if contains(text, dialogue::WORD_YES) && at(dialogue::GHOSTLY_WOLF_OFFER_TOPIC) {
                return Some(answer(dialogue::GHOSTLY_WOLF_SEARCH, 0, Some(WOLF_SEARCH)));
            }
            if !contains(text, dialogue::WORD_YES) && contains(text, dialogue::WORD_NO) {
                return Some(answer(dialogue::GHOSTLY_WOLF_DECLINE, 0, None));
            }
        }
        NPC_A_SWAN => {
            // npc/a_swan.lua:56-88. Stage14 requires five feathers atomically.
            if contains(text, dialogue::WORD_MISSION) {
                return match animals {
                    SWAN_OFFER => Some(answer(
                        dialogue::A_SWAN_OFFER,
                        dialogue::A_SWAN_OFFER_TOPIC,
                        None,
                    )),
                    FEATHERS => None,
                    _ => Some(answer(dialogue::A_SWAN_WAIT, 0, None)),
                };
            }
            if contains(text, dialogue::WORD_YES) && at(dialogue::A_SWAN_OFFER_TOPIC) {
                return Some(answer(dialogue::A_SWAN_SEARCH, 0, Some(SWAN_SEARCH)));
            }
        }
        NPC_CHIEF_GRARKHAROK => {
            // npc/chief_grarkharok.lua:66-72; the Troll Sabotage branches have
            // their own owner and are never claimed by this selector.
            if [
                dialogue::WORD_CLOAK,
                dialogue::WORD_FEATHER,
                dialogue::WORD_SWAN,
                dialogue::WORD_MAIDEN,
            ]
            .iter()
            .any(|word| contains(text, word))
            {
                return Some(if animals == CLOAK {
                    answer(
                        dialogue::CHIEF_GRARKHAROK_CLOAK,
                        topic.map_or(0, |t| t.step),
                        None,
                    )
                } else {
                    answer(dialogue::CHIEF_GRARKHAROK_WAIT, 0, None)
                });
            }
        }
        NPC_AURITA => {
            // npc/aurita.lua:56-108.
            if contains(text, dialogue::WORD_MISSION) {
                return Some(match couple {
                    ..COUPLE_STARTED => {
                        answer(dialogue::AURITA_OFFER, dialogue::AURITA_OFFER_TOPIC, None)
                    }
                    COUPLE_STARTED => answer(dialogue::AURITA_FAIRY, 0, None),
                    COUPLE_ITEM => return None,
                    SUN_CATCHER => answer(dialogue::AURITA_SPELL, 0, None),
                    _ => answer(dialogue::AURITA_THANKS, 0, None),
                });
            }
            if contains(text, dialogue::WORD_STARLIGHT_VIAL)
                || contains(text, dialogue::WORD_EMPTY_STARLIGHT_VIAL)
            {
                return (couple == STARLIGHT_VIAL && value(EMPTY_STARLIGHT_VIAL) >= FLAG_SET)
                    .then(|| answer(dialogue::AURITA_VIAL, topic.map_or(0, |t| t.step), None));
            }
            if contains(text, dialogue::WORD_YES) && at(dialogue::AURITA_OFFER_TOPIC) {
                return Some(answer(dialogue::AURITA_ACCEPT, 0, Some(AURITA_START)));
            }
            if !contains(text, dialogue::WORD_YES) && contains(text, dialogue::WORD_NO) {
                return Some(answer(dialogue::AURITA_DECLINE, 0, None));
            }
        }
        NPC_TAEGEN => {
            // npc/taegen.lua:108-198. Stage2 and topic2/3 require Item facts.
            if contains(text, dialogue::WORD_MISSION) {
                return match couple {
                    ..COUPLE_STARTED => Some(answer(
                        dialogue::TAEGEN_OFFER,
                        dialogue::TAEGEN_OFFER_TOPIC,
                        None,
                    )),
                    COUPLE_STARTED | COUPLE_ITEM => Some(answer(dialogue::TAEGEN_FAIRY, 0, None)),
                    SUN_CATCHER => Some(answer(HERB_REQUEST, dialogue::TAEGEN_HERB_TOPIC, None)),
                    _ => Some(answer(dialogue::TAEGEN_THANKS, 0, None)),
                };
            }
            if contains(text, dialogue::WORD_SUN_CATCHER) {
                return match couple {
                    SUN_CATCHER => Some(answer(
                        dialogue::TAEGEN_HERB,
                        dialogue::TAEGEN_HERB_TOPIC,
                        None,
                    )),
                    STARLIGHT_VIAL => Some(answer(
                        dialogue::TAEGEN_GEMS,
                        dialogue::TAEGEN_GEMS_TOPIC,
                        None,
                    )),
                    _ => None,
                };
            }
            if contains(text, dialogue::WORD_YES) && at(dialogue::TAEGEN_OFFER_TOPIC) {
                return Some(answer(dialogue::TAEGEN_ACCEPT, 0, Some(TAEGEN_START)));
            }
            if !contains(text, dialogue::WORD_YES) && contains(text, dialogue::WORD_NO) {
                return Some(answer(dialogue::TAEGEN_DECLINE, 0, None));
            }
        }
        NPC_VALINDARA => {
            // Only the fenced delivery can finish an outstanding order.
            if contains(text, dialogue::WORD_CLOAK) || contains(text, dialogue::WORD_SWAN) {
                if value(NIGHTMARE) != BARRIER_RESTORED {
                    return Some(answer(
                        dialogue::VALINDARA_WAIT,
                        topic.map_or(0, |t| t.step),
                        None,
                    ));
                }
                if value(CLOAK_PENDING) == FLAG_SET {
                    return None;
                }
                let offer = (value(CLOAK_PHASE) < TASK_STARTED).then_some(CLOAK_OFFER);
                return Some(answer(
                    dialogue::VALINDARA_OFFER,
                    dialogue::VALINDARA_OFFER_TOPIC,
                    offer,
                ));
            }
        }
        NPC_TIRED_TREE => {
            // npc/tired_tree.lua:64-87. Story conclusion also mints map24944.
            let tired = value(&format!("{BASE}{TIRED_TREE_TRACK}"));
            if contains(text, dialogue::WORD_MISSION) || tree_map {
                if tired < TASK_STARTED
                    && value(&format!("{BASE}{TOOTH_FAIRY_TRACK}")) == TASK_FINISHED
                {
                    return Some(answer(
                        dialogue::TIRED_TREE_OFFER,
                        dialogue::TIRED_TREE_OFFER_TOPIC,
                        None,
                    ));
                }
                if tired == TASK_STARTED {
                    return Some(answer(
                        dialogue::TIRED_TREE_STORY,
                        dialogue::TIRED_TREE_STORY_TOPIC,
                        None,
                    ));
                }
                return None;
            }
            if contains(text, dialogue::WORD_YES) {
                if at(dialogue::TIRED_TREE_OFFER_TOPIC) {
                    return Some(answer(dialogue::TIRED_TREE_ACCEPT, 0, Some(TREE_START)));
                }
                if at(dialogue::TIRED_TREE_STORY_TOPIC) {
                    return Some(answer(
                        dialogue::TIRED_TREE_CONTINUE,
                        dialogue::TIRED_TREE_CONTINUE_TOPIC,
                        None,
                    ));
                }
            }
        }
        NPC_GRUMPY_STONE => {
            // npc/grumpy_stone.lua:64-97. The five-stone completion also mints24945.
            let stage = value(&format!("{BASE}{GRUMPY_STONE_TRACK}"));
            if contains(text, dialogue::WORD_MISSION) {
                if stage < TASK_STARTED
                    && value(&format!("{BASE}{TIRED_TREE_TRACK}")) == TASK_FINISHED
                {
                    return Some(answer(
                        dialogue::GRUMPY_STONE_OFFER,
                        dialogue::GRUMPY_STONE_OFFER_TOPIC,
                        None,
                    ));
                }
                if stage == TASK_STARTED
                    && (1..=STONES).any(|i| value(&format!("{BASE}{STONE_TRACK}{i}")) != FLAG_SET)
                {
                    return Some(answer(
                        dialogue::GRUMPY_STONE_WAIT,
                        topic.map_or(0, |t| t.step),
                        None,
                    ));
                }
                return None;
            }
            if contains(text, dialogue::WORD_YES) && at(dialogue::GRUMPY_STONE_OFFER_TOPIC) {
                return Some(answer(dialogue::GRUMPY_STONE_ACCEPT, 0, Some(STONE_START)));
            }
        }
        NPC_MAELYRRA => {
            // Crystal npc/maelyrra.lua:61–170. The Character writer rechecks
            // the combined kill count and Kroazur's flag for the hunt report.
            let nightmare = value(NIGHTMARE);
            if contains(text, dialogue::WORD_MISSION) {
                return Some(match nightmare {
                    ..HUNT => answer(
                        dialogue::MAELYRRA_OFFER,
                        dialogue::MAELYRRA_OFFER_TOPIC,
                        None,
                    ),
                    HUNT..=HUNT_REPORTED => {
                        answer(dialogue::MAELYRRA_HUNT, dialogue::MAELYRRA_HUNT_TOPIC, None)
                    }
                    FAIRY_HUNT..=FAIRIES_REPORTED => answer(
                        dialogue::MAELYRRA_RESCUE,
                        dialogue::MAELYRRA_REPORT_TOPIC,
                        None,
                    ),
                    VESSELS if couple == STARLIGHT_VIAL => answer(
                        dialogue::MAELYRRA_VESSELS,
                        dialogue::MAELYRRA_GATHER_TOPIC,
                        None,
                    ),
                    GATHER_LIGHTS => answer(
                        dialogue::MAELYRRA_GATHER,
                        dialogue::MAELYRRA_RESTORE_TOPIC,
                        None,
                    ),
                    LIGHTS_GATHERED => answer(
                        dialogue::MAELYRRA_RESTORE,
                        dialogue::MAELYRRA_FINISH_TOPIC,
                        None,
                    ),
                    _ => answer(dialogue::MAELYRRA_WAIT, 0, None),
                });
            }
            if contains(text, dialogue::WORD_YES) {
                if at(dialogue::MAELYRRA_OFFER_TOPIC) {
                    return Some(answer(dialogue::MAELYRRA_ACCEPT, 0, Some(MAELYRRA_START)));
                }
                if at(dialogue::MAELYRRA_HUNT_TOPIC) {
                    if nightmare == HUNT_REPORTED {
                        return Some(answer(
                            dialogue::MAELYRRA_REPORTED,
                            dialogue::MAELYRRA_RESCUE_TOPIC,
                            None,
                        ));
                    }
                    if nightmare == HUNT && nightmare_report_ready(tracks) {
                        return Some(answer(
                            dialogue::MAELYRRA_REPORT,
                            dialogue::MAELYRRA_RESCUE_TOPIC,
                            Some(NIGHTMARE_REPORT),
                        ));
                    }
                    return Some(answer(dialogue::MAELYRRA_INCOMPLETE, 0, None));
                }
                if at(dialogue::MAELYRRA_RESCUE_TOPIC) {
                    return Some(answer(dialogue::MAELYRRA_FREE, 0, Some(MAELYRRA_FAIRIES)));
                }
                if at(dialogue::MAELYRRA_REPORT_TOPIC) {
                    if value(FAIRIES) == FAIRY_TARGET && value(MOON_MIRROR) == FLAG_SET {
                        return Some(answer(
                            dialogue::MAELYRRA_RESCUED,
                            dialogue::MAELYRRA_VESSELS_TOPIC,
                            Some(MAELYRRA_FAIRIES_REPORT),
                        ));
                    }
                    return Some(if nightmare == FAIRIES_REPORTED {
                        answer(
                            dialogue::MAELYRRA_REMINDER,
                            dialogue::MAELYRRA_VESSELS_TOPIC,
                            None,
                        )
                    } else {
                        answer(dialogue::MAELYRRA_CAPTIVE, 0, None)
                    });
                }
                if at(dialogue::MAELYRRA_VESSELS_TOPIC) {
                    return Some(answer(
                        dialogue::MAELYRRA_REQUEST,
                        0,
                        Some(MAELYRRA_VESSELS),
                    ));
                }
                if at(dialogue::MAELYRRA_GATHER_TOPIC) {
                    return Some(answer(
                        dialogue::MAELYRRA_COLLECT,
                        0,
                        Some(MAELYRRA_GATHER_LIGHTS),
                    ));
                }
                // Topics7/8 require current held items or an atomic bag mint.
            } else if contains(text, dialogue::WORD_NO) {
                return Some(answer(dialogue::MAELYRRA_DECLINE, 0, None));
            }
        }
        NPC_DANCING_FAIRY => {
            // npc/dancing_fairy.lua:56-82. Source topic1 has no writer in this
            // NPC; do not fabricate a route to its otherwise unreachable yes.
            // Global spoiler revision 1202454 accepts "fishtail" for the spell.
            if contains(text, dialogue::WORD_SPELL) || contains(text, dialogue::WORD_FISHTAIL) {
                return Some(
                    if couple == COUPLE_STARTED && value(COUPLE_PROGRESS) == FLAG_SET {
                        answer(dialogue::DANCING_FAIRY_SPELL, 0, Some(FAIRY_SPELL))
                    } else {
                        answer(dialogue::DANCING_FAIRY_WAIT, 0, None)
                    },
                );
            }
            if !contains(text, dialogue::WORD_YES) && contains(text, dialogue::WORD_NO) {
                return Some(answer(dialogue::DANCING_FAIRY_DECLINE, 0, None));
            }
        }
        NPC_TOOTH_FAIRY => {
            // The fenced reward owner handles the item exchanges from
            // npc/tooth_fairy.lua:69-130. The older dialogue can still resume an offer.
            if contains(text, dialogue::WORD_MISSION) {
                return None;
            }
            if [
                dialogue::WORD_CAUSE,
                dialogue::WORD_TOOTH,
                dialogue::WORD_TEETH,
                dialogue::WORD_FANG,
            ]
            .iter()
            .any(|word| contains(text, word))
                && value(&format!("{BASE}{TOOTH_FAIRY_TRACK}")) == TASK_FINISHED
            {
                let collection = value(&format!("{BASE}{TEETH_COLLECTION_TRACK}"));
                if collection < TASK_STARTED {
                    // Consecutive if statements observe the just-written one,
                    // so both literal replies belong to one atomic operation.
                    return Some(Choice {
                        topic: Some(Topic {
                            npc,
                            step: dialogue::TOOTH_FAIRY_TEETH_TOPIC,
                        }),
                        branches: vec![dialogue::TOOTH_FAIRY_OFFER, dialogue::TOOTH_FAIRY_REMINDER],
                        transition: Some(TOOTH_COLLECTION_OFFER),
                    });
                }
                if collection == TASK_STARTED {
                    return Some(answer(
                        dialogue::TOOTH_FAIRY_REMINDER,
                        dialogue::TOOTH_FAIRY_TEETH_TOPIC,
                        None,
                    ));
                }
            }
            // The six-item hand-in belongs to the fenced reward owner.
        }
        _ => return None,
    }
    None
}

/// Crystal data/npclib/npc.lua:13-20: an alphanumeric prefix anywhere vetoes
/// the match. The donor does not require a right-hand word boundary.
fn contains(text: &str, keyword: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let mut found = false;
    for (index, _) in lower.match_indices(keyword) {
        if index > 0 && lower.as_bytes()[index - 1].is_ascii_alphanumeric() {
            return false;
        }
        found = true;
    }
    found
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u8,
    source_revision: String,
    npcs: Vec<Npc>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Npc {
    npc: String,
    source: String,
    intercepted_keywords: Vec<InterceptedKeyword>,
    branches: Vec<Branch>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InterceptedKeyword {
    line: u16,
    keywords: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Branch {
    line: u16,
    reply: Vec<String>,
}

fn dialogue() -> Option<&'static Document> {
    static CONTENT: std::sync::LazyLock<Option<Document>> = std::sync::LazyLock::new(|| {
        let data: Document = serde_json::from_str(include_str!(
            "../../../../../content/dialogues/quests-2/threatened-dreams.json"
        ))
        .ok()?;
        if data.schema != 1
            || data.source_revision != "201189f871d23597b82caf88fd611454a2ddefb8"
            || data.npcs.len() > 20
        {
            return None;
        }
        let mut keys = std::collections::BTreeSet::new();
        for npc in &data.npcs {
            if !keys.insert(&npc.npc) || !npc.source.starts_with("zimbadev/crystalserver@201189f871d23597b82caf88fd611454a2ddefb8:data-global/npc/") || npc.branches.len() > 256 { return None; }
            let mut intercepted_lines = std::collections::BTreeSet::new();
            if npc.intercepted_keywords.len() > 128
                || npc.intercepted_keywords.iter().any(|entry| {
                    entry.line == 0
                        || !intercepted_lines.insert(entry.line)
                        || entry.keywords.is_empty()
                        || entry.keywords.len() > 3
                        || entry.keywords.iter().any(|word| {
                            word.is_empty()
                                || word.len() > 64
                                || !word.bytes().all(|byte| {
                                    byte.is_ascii_lowercase() || matches!(byte, b' ' | b'\'')
                                })
                        })
                })
            {
                return None;
            }
            let mut lines = std::collections::BTreeSet::new();
            for branch in &npc.branches {
                if !lines.insert(branch.line)
                    || branch.reply.is_empty()
                    || branch.reply.len() > 32
                    || branch
                        .reply
                        .iter()
                        .any(|text| text.is_empty() || text.len() > 2048 || text.contains('\0'))
                {
                    return None;
                }
            }
        }
        Some(data)
    });
    CONTENT.as_ref()
}

/// Crystal keyword_handler.lua:55-68,178-189: every literal is searched from
/// the beginning, and their first matches must be nondecreasing. There is no
/// word boundary. The generator rejects patterns, conditions and side effects.
fn keyword_handler_intercepts(npc: &str, text: &str) -> Option<bool> {
    let entry = dialogue()?.npcs.iter().find(|entry| entry.npc == npc)?;
    let message = text.to_ascii_lowercase();
    Some(entry.intercepted_keywords.iter().any(|entry| {
        let mut previous = 0;
        entry.keywords.iter().all(|keyword| {
            let Some(start) = message.find(keyword.as_str()) else {
                return false;
            };
            if start < previous {
                return false;
            }
            previous = start;
            true
        })
    }))
}

#[must_use]
pub fn reply(npc: &str, line: u16) -> Option<&'static [String]> {
    dialogue()?
        .npcs
        .iter()
        .find(|n| n.npc == npc)?
        .branches
        .iter()
        .find(|b| b.line == line)
        .map(|b| b.reply.as_slice())
}

fn source_state(revision: &str) -> Result<super::loader::LoweredQuestState, String> {
    super::loader::parse_quest_state(
        include_str!("../../../../../content/quests/threatened-dreams-npc.json"),
        revision,
    )
    .map_err(|e| format!("{e:?}"))
}

pub(super) fn shared_transitions() -> Result<Vec<super::QuestTransition>, String> {
    let source = source_state("threatened-dreams-owner")?;
    let shared = mechanic_tables::get().list(List::ThreatenedDreamsShared);
    Ok(source
        .catalogue()
        .transitions
        .values()
        .filter(|transition| {
            transition
                .effects
                .iter()
                .any(|effect| effect.track == ANIMALS)
                || shared.contains(&transition.key.as_str())
        })
        .cloned()
        .collect())
}

pub(super) fn extend(
    catalogue: super::QuestStateCatalogue,
) -> Result<super::QuestStateCatalogue, String> {
    let overlay = source_state(catalogue.content_revision())?;
    let mut tracks = catalogue.tracks.clone();
    let mut transitions = catalogue.transitions.clone();
    for (key, track) in &overlay.catalogue().tracks {
        if tracks.get(key).is_some_and(|existing| existing != track) {
            return Err(format!("Threatened Dreams track conflict {key}"));
        }
        tracks.insert(key.clone(), track.clone());
    }
    for (key, transition) in &overlay.catalogue().transitions {
        if transitions
            .insert(key.clone(), transition.clone())
            .is_some()
        {
            return Err(format!("Threatened Dreams transition conflict {key}"));
        }
    }
    super::QuestStateCatalogue::new(
        catalogue.content_revision,
        tracks.into_values().collect(),
        transitions.into_values().collect(),
    )
    .map_err(|e| format!("{e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::mechanic_facts::expected;

    #[test]
    fn threatened_keyword_handler_lore_cannot_open_or_confirm_a_mission() -> Result<(), String> {
        // Crystal201189f npc_handler.lua:446-451 runs KeywordHandler before
        // CALLBACK_MESSAGE_DEFAULT; alkestios.lua:115 consumes any "deer" match.
        let empty = BTreeMap::new();
        for message in ["help deer", "help xdeer", "help DeEr"] {
            if let Some(choice) = choose(ALKESTIOS, message, None, &empty) {
                assert!(
                    choice.transition.is_none(),
                    "static lore cannot write state"
                );
                assert!(
                    choice.topic.is_none(),
                    "static lore cannot open the help topic"
                );
            }
        }
        let offer = choose(ALKESTIOS, "help", None, &empty).ok_or("source help offer")?;
        for message in ["yes deer", "yes xdeer", "yes DeEr"] {
            if let Some(choice) = choose(ALKESTIOS, message, offer.topic, &empty) {
                assert!(
                    choice.transition.is_none(),
                    "static lore cannot confirm the mission"
                );
                assert_eq!(
                    choice.topic, offer.topic,
                    "StdModule.say preserves the topic"
                );
            }
        }
        assert!(
            choose(ALKESTIOS, "yes", offer.topic, &empty)
                .ok_or("plain confirmation")?
                .transition
                .is_some()
        );
        Ok(())
    }

    #[test]
    fn threatened_keyword_handler_other_source_npcs_preserve_their_topics() {
        // grumpy_stone.lua:102/109, tired_tree.lua:98, tooth_fairy.lua:138/140.
        // Multi-keyword registrations require every literal in source order.
        for (npc, message, prerequisite) in [
            (
                expected::GRUMPY_STONE,
                "mission name",
                "mission04/tired_tree",
            ),
            (
                expected::GRUMPY_STONE,
                "mission thais carlin venore",
                "mission04/tired_tree",
            ),
            (expected::TIRED_TREE, "mission job", "mission04/tooth_fairy"),
            (
                expected::TOOTH_FAIRY,
                "cause tooth fairy",
                "mission04/tooth_fairy",
            ),
            (
                expected::TOOTH_FAIRY,
                "cause fae siblings",
                "mission04/tooth_fairy",
            ),
        ] {
            let tracks = BTreeMap::from([(format!("{BASE}{prerequisite}"), 2)]);
            if let Some(choice) = choose(npc, message, None, &tracks) {
                assert!(
                    choice.transition.is_none(),
                    "intercepted source input: {npc}: {message}"
                );
                assert!(
                    choice.topic.is_none(),
                    "intercepted source input: {npc}: {message}"
                );
            }
        }
    }

    #[test]
    fn threatened_keyword_handler_focus_words_cannot_confirm_the_help_topic() -> Result<(), String>
    {
        // Crystal201189f modules.lua:5-8,286-310,361-387: the source FocusModule
        // returns true before default callback handling, including a regreeting.
        let empty = BTreeMap::new();
        let offer = choose(ALKESTIOS, "help", None, &empty).ok_or("source help offer")?;
        for message in ["yes hi", "yes hello", "yes trade", "yes offers"] {
            if let Some(choice) = choose(ALKESTIOS, message, offer.topic, &empty) {
                assert!(
                    choice.transition.is_none(),
                    "FocusModule must intercept {message}"
                );
                assert_eq!(
                    choice.topic, offer.topic,
                    "no default callback topic change"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn threatened_keyword_handler_lists_are_ordered_and_not_alternative_words() -> Result<(), String>
    {
        let stone = expected::GRUMPY_STONE;
        let tracks = BTreeMap::from([(format!("{BASE}mission04/tired_tree"), 2)]);
        assert!(choose(stone, "mission thais carlin venore", None, &tracks).is_none());
        for message in ["mission thais", "mission venore carlin thais"] {
            assert_eq!(
                choose(stone, message, None, &tracks)
                    .ok_or("unintercepted mission")?
                    .topic,
                Some(Topic {
                    npc: stone,
                    step: 1
                }),
            );
        }
        assert_eq!(
            keyword_handler_intercepts(expected::CHIEF_GRARKHAROK, "cloak money"),
            Some(true),
            "a source alias inherits the earlier plain-speech callback",
        );
        Ok(())
    }

    #[test]
    fn threatened_animals_start_requires_exact_npc_topic_and_source_precedence()
    -> Result<(), String> {
        let empty = BTreeMap::new();
        assert!(choose(ALKESTIOS, "yes", None, &empty).is_none());
        let offer = choose(ALKESTIOS, "help", None, &empty).ok_or("source help offer")?;
        assert_eq!(
            offer.topic,
            Some(Topic {
                npc: ALKESTIOS,
                step: 1
            })
        );
        assert_eq!(offer.branches, [80]);
        let accepted = choose(ALKESTIOS, "yes", offer.topic, &empty).ok_or("source acceptance")?;
        assert_eq!(accepted.transition, Some(expected::ALKESTIOS_START));
        assert!(choose(expected::IKASSIS, "yes", offer.topic, &empty).is_none());
        // Source `mission` is the earlier elseif, even when help occurs too.
        assert!(choose(ALKESTIOS, "mission help", None, &empty).is_none());
        let begun = BTreeMap::from([(QUESTLINE.into(), 1)]);
        let repeated = choose(ALKESTIOS, "yes", offer.topic, &begun).ok_or("already begun")?;
        assert!(repeated.transition.is_none());
        assert_eq!(repeated.branches, [88]);
        Ok(())
    }

    #[test]
    fn threatened_completed_wolf_is_idempotent_and_missing_inventory_is_not_success()
    -> Result<(), String> {
        let wolf = expected::GHOSTLY_WOLF;
        let at_nine = BTreeMap::from([(ANIMALS.into(), 9)]);
        assert_eq!(
            choose(wolf, "mission", None, &at_nine)
                .ok_or("wolf completion")?
                .transition,
            Some(expected::WOLF_PEACE)
        );
        let at_ten = BTreeMap::from([(ANIMALS.into(), 10)]);
        assert!(
            choose(wolf, "mission", None, &at_ten)
                .ok_or("wolf acknowledgement")?
                .transition
                .is_none()
        );
        let swan = BTreeMap::from([(ANIMALS.into(), 14)]);
        assert!(
            choose(expected::A_SWAN, "mission", None, &swan).is_none(),
            "the five-feather hand-in must reach the inventory owner, not a state-only grant"
        );
        Ok(())
    }

    #[test]
    fn threatened_expansion_maelyrra_source_topic_and_atomic_start() -> Result<(), String> {
        let npc = expected::MAELYRRA;
        let empty = BTreeMap::new();
        assert!(choose(npc, "yes", None, &empty).is_none());
        let offered = choose(npc, "mission", None, &empty).ok_or("source mission offer")?;
        assert_eq!(offered.branches, [63]);
        let accepted = choose(npc, "yes", offered.topic, &empty).ok_or("source accepted start")?;
        assert_eq!(accepted.transition, Some(expected::MAELYRRA_START));
        assert_eq!(accepted.branches, [86]);
        let data = super::super::loader::parse_quest_state(
            include_str!("../../../../../content/quests/threatened-dreams-npc.json"),
            "threatened-test",
        )
        .map_err(|e| format!("{e:?}"))?;
        let catalogue = data.catalogue();
        let rule = catalogue
            .transition(accepted.transition.ok_or("transition")?)
            .ok_or("source start")?;
        let changes = catalogue
            .evaluate(
                rule,
                &BTreeMap::from([
                    (expected::ENFEEBLED_COUNT.into(), 123),
                    (expected::FRAZZLEMAWS_COUNT.into(), 77),
                ]),
                0,
            )
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            changes.len(),
            6,
            "all five source writes and the legacy journal mirror are atomic"
        );
        for change in &changes {
            if change.track.ends_with("_count") {
                assert_eq!(change.after, 0);
            }
        }
        assert!(
            changes
                .iter()
                .any(|c| c.track.ends_with("/kroazur_access") && c.after == 1)
        );
        assert!(changes.iter().any(|c| c.track == QUESTLINE && c.after == 2));
        Ok(())
    }

    #[test]
    fn threatened_expansion_maelyrra_each_state_only_followup_keeps_source_guards()
    -> Result<(), String> {
        let npc = expected::MAELYRRA;
        let nightmare = expected::NIGHTMARE_INTRUDERS;
        let data = super::super::loader::parse_quest_state(
            include_str!("../../../../../content/quests/threatened-dreams-npc.json"),
            "threatened-test",
        )
        .map_err(|e| format!("{e:?}"))?;
        for (topic, line, key, value) in [
            (3, 109, "maelyrra-fairies", 3),
            (5, 130, "maelyrra-vessels", 5),
            (6, 137, "maelyrra-gather-lights", 6),
        ] {
            let answer = choose(
                npc,
                "yes",
                Some(Topic { npc, step: topic }),
                &BTreeMap::new(),
            )
            .ok_or("source topic continuation")?;
            assert_eq!(answer.branches, [line]);
            let rule_key = format!("{}{key}", expected::DREAMS_TRANSITION);
            assert_eq!(answer.transition, Some(rule_key.as_str()));
            let rule = data
                .catalogue()
                .transition(&rule_key)
                .ok_or("source continuation transition")?;
            let changes = data
                .catalogue()
                .evaluate(rule, &BTreeMap::new(), 0)
                .map_err(|e| format!("{e:?}"))?;
            assert!(
                changes
                    .iter()
                    .any(|c| c.track == nightmare && c.after == value)
            );
        }
        let fairies = expected::FAIRIES_COUNTER;
        let mirror = expected::DARK_MOON_MIRROR;
        let tracks = BTreeMap::from([(fairies.into(), 5), (mirror.into(), 1)]);
        let answer = choose(npc, "yes", Some(Topic { npc, step: 4 }), &tracks)
            .ok_or("source fairies report")?;
        assert_eq!(answer.branches, [119]);
        let rule = data
            .catalogue()
            .transition(answer.transition.ok_or("fairies transition")?)
            .ok_or("rule")?;
        assert!(data.catalogue().evaluate(rule, &tracks, 0).is_ok());
        for missing in [fairies, mirror] {
            let mut stale = tracks.clone();
            stale.insert(missing.into(), 0);
            assert!(
                data.catalogue().evaluate(rule, &stale, 0).is_err(),
                "guard {missing} must be checked in the writer"
            );
        }
        Ok(())
    }

    #[test]
    fn threatened_expansion_fairy_spell_and_teeth_offer_keep_two_source_reads() -> Result<(), String>
    {
        let npc = expected::DANCING_FAIRY;
        let progress = expected::UNLIKELY_COUPLE;
        let tracks = BTreeMap::from([(COUPLE.into(), 1), (progress.into(), 1)]);
        let selected = choose(npc, "spell yes", None, &tracks).ok_or("source spell priority")?;
        assert_eq!(selected.branches, [58]);
        let data = super::super::loader::parse_quest_state(
            include_str!("../../../../../content/quests/threatened-dreams-npc.json"),
            "threatened-test",
        )
        .map_err(|e| format!("{e:?}"))?;
        let rule = data
            .catalogue()
            .transition(selected.transition.ok_or("spell transition")?)
            .ok_or("spell rule")?;
        assert!(data.catalogue().evaluate(rule, &tracks, 0).is_ok());
        for changed in [COUPLE, progress] {
            let mut stale = tracks.clone();
            stale.insert(changed.into(), 0);
            assert!(data.catalogue().evaluate(rule, &stale, 0).is_err());
        }
        let tooth = expected::TOOTH_FAIRY;
        let tooth_flag = format!("{BASE}mission04/tooth_fairy");
        let teeth = format!("{BASE}mission04/teeth_collection");
        let available = BTreeMap::from([(tooth_flag.clone(), 2)]);
        let offer =
            choose(tooth, "cause", None, &available).ok_or("source tooth collection offer")?;
        assert_eq!(
            offer.branches,
            [109, 116],
            "consecutive source if statements both reply after the flag becomes one"
        );
        assert_eq!(
            offer.topic,
            Some(Topic {
                npc: tooth,
                step: 2
            })
        );
        let rule = data
            .catalogue()
            .transition(offer.transition.ok_or("teeth transition")?)
            .ok_or("teeth rule")?;
        assert!(data.catalogue().evaluate(rule, &available, 0).is_ok());
        let stale = BTreeMap::from([(tooth_flag, 1), (teeth, 0)]);
        assert!(data.catalogue().evaluate(rule, &stale, 0).is_err());
        assert!(
            choose(tooth, "mission cause", None, &available).is_none(),
            "the earlier level and mint branch stays deferred as a whole"
        );
        Ok(())
    }

    #[test]
    fn threatened_expansion_reports_the_nightmare_hunt_and_defers_held_inventory()
    -> Result<(), String> {
        let npc = expected::MAELYRRA;
        let tracks = BTreeMap::from([
            (expected::NIGHTMARE_INTRUDERS.into(), 1),
            (expected::ENFEEBLED_COUNT.into(), 150),
            (expected::FRAZZLEMAWS_COUNT.into(), 50),
            (expected::KROAZUR_KILL.into(), 1),
        ]);
        let report =
            choose(npc, "yes", Some(Topic { npc, step: 2 }), &tracks).ok_or("nightmare report")?;
        assert_eq!(report.branches, [98]);
        assert_eq!(report.transition, Some(NIGHTMARE_REPORT));
        assert_eq!(report.topic, Some(Topic { npc, step: 3 }));
        for step in [7, 8] {
            assert!(
                choose(npc, "yes", Some(Topic { npc, step }), &tracks).is_none(),
                "no atomic source guard or inventory owner for this completion"
            );
        }
        assert!(
            choose(
                expected::TOOTH_FAIRY,
                "yes",
                Some(Topic {
                    npc: expected::TOOTH_FAIRY,
                    step: 2
                }),
                &tracks
            )
            .is_none()
        );
        assert!(!contains("yes xyes", "yes"));
        assert!(contains("yesplease", "yes"));
        Ok(())
    }
}
