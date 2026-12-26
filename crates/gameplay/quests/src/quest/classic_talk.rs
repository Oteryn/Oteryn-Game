//! Dedicated Crystal 201189f NPC branch selection for batch-2 classics.
//! Sources: data-global/npc/{mr_morris,woblin,jerom,rottin_wood,the_queen_of_the_banshees}.lua;
//! every reply key is its npcHandler:say line in the pinned source.
//! Shared item exchanges and the final Queen teleport are explicitly deferred by ANSWER6589521017.
use crate::r4_entries::{R4_CLASSIC_TALK, parse_rows};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::LazyLock};

use crate::quest::mechanic_facts::facts;

facts!(
    "../../../../../content/quests/mechanic-facts/classic-talk.json",
    pub MORRIS: str = morris,
    pub WOBLIN: str = woblin,
    pub JEROM: str = jerom,
    pub QUEEN: str = queen,
    pub ROTTIN: str = rottin,
    DAWN: str = dawn,
    BANSHEE: str = banshee,
    pub TROLL: str = troll,
    pub ROTTIN_STATE: str = rottin_state,
    LUCKY_LOOP_COOLDOWN: str = lucky_loop_cooldown,
    HANDYMAN_COOLDOWN: str = handyman_cooldown,
    REPEAT_TASK_COOLDOWN_SECONDS: i64 = repeat_task_cooldown_seconds,
    pub ROTTIN_WALLCOUNT: str = rottin_wallcount,
    FIND_OLD_NASTY_TRANSITION: str = find_old_nasty_transition,
    START_TRANSITION: str = start_transition,
    START_DISREPAIR_TRANSITION: str = start_disrepair_transition,
    THE_STOLEN_LOG_BOOK_TRACK: str = the_stolen_log_book_track,
    THE_DORM_KEY_TRACK: str = the_dorm_key_track,
    LAST_SEAL_TRACK: str = last_seal_track,
    QUESTLINE_TRACK: str = questline_track,
    TASK01_TRACK: str = task01_track,
    TASK02_TRACK: str = task02_track,
    HUNT_TARGET: i64 = hunt_target,
    WALL_TARGET: i64 = wall_target,
    STARTED: i64 = started,
    FETCH_READY: i64 = fetch_ready,
    DORM_READY: i64 = dorm_ready,
    NASTY_OFFERED: i64 = nasty_offered,
    NECKLACE_READY: i64 = necklace_ready,
    ROTTIN_STARTED: i64 = rottin_started,
    LUCKY_UNLOCKED: i64 = lucky_unlocked,
    DISREPAIR: i64 = disrepair,
    REPAIRS_UNLOCKED: i64 = repairs_unlocked,
    ROTTIN_DONE: i64 = rottin_done,
    SEALS: [[str; 3]; 6] = seals,
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    Morris(u8),
    Woblin(u8),
    Jerom,
    Queen(u8),
    Rottin(u8),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub topic: Option<Topic>,
    pub branches: Vec<&'static str>,
    pub transition: Option<&'static str>,
    pub deferred: bool,
}

fn choice(topic: Option<Topic>, branch: &'static str, transition: Option<&'static str>) -> Choice {
    Choice {
        topic,
        branches: vec![branch],
        transition,
        deferred: false,
    }
}

// Shared item/teleport owners are explicitly outside this batch:
// https://github.com/Oteryn/Oteryn-Game/pull/2844#issuecomment-6589521017 (5).
fn deferred(topic: Option<Topic>) -> Choice {
    Choice {
        topic,
        branches: Vec::new(),
        transition: None,
        deferred: true,
    }
}

/// Crystal data/npclib/npc.lua:13-20. `%w+keyword` anywhere vetoes the match;
/// a right word boundary is deliberately not added to the donor's predicate.
#[must_use]
pub fn contains(text: &str, keyword: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let occurrences: Vec<_> = lower
        .match_indices(keyword)
        .map(|(index, _)| index)
        .collect();
    !occurrences.is_empty()
        && !occurrences
            .into_iter()
            .any(|index| index > 0 && lower.as_bytes()[index - 1].is_ascii_alphanumeric())
}

fn value(tracks: &BTreeMap<String, i64>, prefix: &str, name: &str) -> i64 {
    tracks.get(&format!("{prefix}{name}")).copied().unwrap_or(0)
}

// These source StdModule.say registrations precede each NPC's FocusModule and
// default callback. They belong to the existing static dialogue route, so this
// adapter must not turn a mixed message into a quest offer or confirmation.
fn static_keyword_intercepts(npc: &str, text: &str) -> bool {
    let registrations: &[&[&str]] = match npc {
        // Crystal201189f data-global/npc/mr_morris.lua:287-396.
        MORRIS => &[
            &["quest"],
            &["mission"],
            &["fetch"],
            &["kill"],
            &["name"],
            &["job"],
            &["dawnport"],
            &["secrets of dawnport"],
            &["archeological"],
            &["rookgaard"],
            &["coltrayne"],
            &["garamond"],
            &["hamish"],
            &["mr morris"],
            &["oressa"],
            &["plunderpurse"],
            &["inigo"],
            &["richard"],
            &["ser tybald"],
            &["wentworth"],
            &["menesto"],
            &["woblin"],
        ],
        // Crystal201189f data-global/npc/woblin.lua:124-159.
        WOBLIN => &[
            &["goblins"],
            &["minotaur"],
            &["troll"],
            &["dwarf", "dwarves"],
            &["cyclops"],
            &["quest"],
            &["help"],
            &["trade", "offer"],
            &["key"],
        ],
        // Crystal201189f data-global/npc/jerom.lua:89-131, including aliases.
        JEROM => &[
            &["ankrahmun"],
            &["bat"],
            &["bug"],
            &["lion"],
            &["wolf"],
            &["deer"],
            &["rotworm"],
            &["slime"],
            &["squirrel"],
            &["carlin"],
            &["cat"],
            &["daniel"],
            &["steelsoul"],
            &["dog"],
            &["edron"],
            &["farm"],
            &["pet"],
            &["country"],
            &["frog"],
            &["job"],
            &["mood"],
            &["work"],
            &["king"],
            &["tibianus"],
            &["liberty bay"],
            &["name"],
            &["parrot"],
            &["port hope"],
            &["races"],
            &["rat"],
            &["revenge"],
            &["ship"],
            &["snake"],
            &["spider"],
            &["thais"],
            &["trade"],
            &["merchant"],
            &["troll"],
            &["rock"],
            &["what"],
            &["happen"],
            &["house"],
            &["accident"],
        ],
        // Crystal201189f data-global/npc/the_queen_of_the_banshees.lua:179-213.
        QUEEN => &[
            &["name"],
            &["destruction"],
            &["last"],
            &["stay"],
            &["guardian"],
            &["place"],
            &["race"],
            &["seed"],
            &["complex"],
            &["ghostlands"],
            &["banshee"],
        ],
        _ => return false,
    };
    let lower = text.to_ascii_lowercase();
    registrations.iter().any(|words| {
        // keyword_handler.lua:57-68 uses the first substring occurrence of
        // every keyword in registration order, with no word-boundary guard.
        let mut previous = 0;
        words.iter().all(|word| {
            let Some(index) = lower.find(*word) else {
                return false;
            };
            if index < previous {
                return false;
            }
            previous = index;
            true
        })
    })
}

/// Topic identity is checked against the live conversation by the dispatch adapter.
#[must_use]
pub fn choose(
    npc: &str,
    text: &str,
    topic: Option<Topic>,
    tracks: &BTreeMap<String, i64>,
) -> Option<Choice> {
    // npc_handler.lua:446-451 never calls CALLBACK_MESSAGE_DEFAULT after one
    // of these earlier handlers accepts the message. Returning None leaves
    // the existing quest topic intact and selects no durable transition.
    if static_keyword_intercepts(npc, text) || super::quests_2_focus::intercepts(text) {
        return None;
    }
    match npc {
        MORRIS => morris(text, topic, tracks),
        WOBLIN => woblin(text, topic, tracks),
        JEROM => jerom(text, topic, tracks),
        QUEEN => queen(text, topic, tracks),
        ROTTIN => rottin(text, topic, tracks),
        _ => None,
    }
}

/// A `yes` topic of Morris and, when it also has one, its kill task.
#[derive(Clone, Copy)]
struct MorrisRow {
    topic: u8,
    line: &'static str,
    transition: &'static str,
    hunt: Option<Hunt>,
    offer: Option<Offer>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Offer {
    #[serde(deserialize_with = "super::mechanic_tables::leaked")]
    word: super::mechanic_tables::Key,
    #[serde(deserialize_with = "super::mechanic_tables::leaked")]
    track: super::mechanic_tables::Key,
    #[serde(deserialize_with = "super::mechanic_tables::leaked")]
    line: super::mechanic_tables::Key,
}

#[derive(Clone, Copy)]
struct Hunt {
    word: &'static str,
    active: &'static str,
    count: &'static str,
    offer: &'static str,
    unfinished: &'static str,
}

/// One row of `content/quests/classic-talk`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    topic: u8,
    line: String,
    transition: String,
    #[serde(default)]
    hunt: Option<HuntRow>,
    offer: Option<Offer>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HuntRow {
    word: String,
    active: String,
    count: String,
    offer: String,
    unfinished: String,
}

// The rows live as long as the process: each text is kept once.
fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn parse(documents: &[(&str, &str)]) -> Result<Vec<MorrisRow>, String> {
    let mut rows: Vec<MorrisRow> = Vec::new();
    for (name, row) in parse_rows::<Row>(documents)? {
        if rows.iter().any(|known| known.topic == row.topic) {
            return Err(format!("{name}: duplicate Morris topic {}", row.topic));
        }
        if row.offer.is_some() == row.hunt.is_some()
            || row.offer.is_some_and(|offer| {
                offer.word.is_empty()
                    || offer.track.is_empty()
                    || offer.line.is_empty()
                    || rows
                        .iter()
                        .filter_map(|known| known.offer)
                        .any(|known| known.word == offer.word || known.track == offer.track)
            })
        {
            return Err(format!("{name}: invalid Morris offer {}", row.topic));
        }
        rows.push(MorrisRow {
            offer: row.offer,
            topic: row.topic,
            line: leak(row.line),
            transition: leak(row.transition),
            hunt: row.hunt.map(|hunt| Hunt {
                word: leak(hunt.word),
                active: leak(hunt.active),
                count: leak(hunt.count),
                offer: leak(hunt.offer),
                unfinished: leak(hunt.unfinished),
            }),
        });
    }
    Ok(rows)
}

static MORRIS_ROWS: LazyLock<Result<Vec<MorrisRow>, String>> =
    LazyLock::new(|| parse(R4_CLASSIC_TALK));

/// The dialogue cannot report an invalid document, so the loader refuses it first.
pub(super) fn check() -> Result<(), String> {
    MORRIS_ROWS.as_ref().map(|_| ()).map_err(Clone::clone)
}

fn morris_table() -> &'static [MorrisRow] {
    MORRIS_ROWS.as_ref().map_or(&[], Vec::as_slice)
}

fn morris_row(topic: u8) -> Option<&'static MorrisRow> {
    morris_table().iter().find(|row| row.topic == topic)
}

fn morris(text: &str, topic: Option<Topic>, tracks: &BTreeMap<String, i64>) -> Option<Choice> {
    // mr_morris.lua:77-151: branch precedence is amulet, log book, herbs, key, yes.
    for row in morris_table() {
        let Some(Offer { word, track, line }) = row.offer else {
            continue;
        };
        let number = row.topic;
        if contains(text, word) {
            let stage = value(tracks, DAWN, track);
            return if stage < STARTED {
                Some(choice(Some(Topic::Morris(number)), line, None))
            } else if (word == "amulet" || word == "herbs") && stage == FETCH_READY
                || word == "log book"
                    && stage == STARTED
                    && value(tracks, DAWN, THE_STOLEN_LOG_BOOK_TRACK) == STARTED
            {
                // mr_morris.lua:85-94,106-115,127-135. A success line or
                // completion flag must never substitute for the deferred reward.
                Some(deferred(topic))
            } else if word == "key" && stage == DORM_READY {
                Some(choice(Some(Topic::Morris(5)), "line-149", None))
            } else {
                None
            };
        }
    }
    if contains(text, "yes") {
        let Topic::Morris(number) = topic? else {
            return None;
        };
        if number == 5 {
            return Some(deferred(topic));
        }
        let row = morris_row(number)?;
        return Some(choice(None, row.line, Some(row.transition)));
    }
    // mr_morris.lua:226-281: qualification and cap are independent of reward delivery.
    for (number, hunt) in morris_table()
        .iter()
        .filter_map(|row| Some((row.topic, row.hunt?)))
    {
        let Hunt {
            word,
            active,
            count,
            offer,
            unfinished,
        } = hunt;
        if !contains(text, word) {
            continue;
        }
        let stage = value(tracks, DAWN, active);
        return if stage < STARTED {
            Some(choice(Some(Topic::Morris(number)), offer, None))
        } else if stage == STARTED && value(tracks, DAWN, count) < HUNT_TARGET {
            Some(choice(topic, unfinished, None))
        } else if stage == STARTED && value(tracks, DAWN, count) >= HUNT_TARGET {
            Some(deferred(topic))
        } else if word == "minotaur" && stage > STARTED {
            Some(choice(topic, "line-280", None))
        } else {
            None
        };
    }
    None
}

fn woblin(text: &str, topic: Option<Topic>, tracks: &BTreeMap<String, i64>) -> Option<Choice> {
    // woblin.lua:63-100 has consecutive ifs, not an elseif chain. A message such as
    // "precious reward" therefore emits both literal replies and advances once.
    let mut next = topic;
    let mut branches = Vec::new();
    let mut transition = None;
    let mut stage = value(tracks, DAWN, THE_DORM_KEY_TRACK);
    if contains(text, "precious") {
        if stage < STARTED {
            branches.push("line-65");
            next = None;
        } else if stage == STARTED {
            branches.push("line-69");
            next = Some(Topic::Woblin(1));
        } else if stage >= DORM_READY {
            branches.push("line-79");
            next = None;
        }
    }
    if contains(text, "reward") && next == Some(Topic::Woblin(1)) {
        branches.push("line-86");
        next = None;
        stage = NASTY_OFFERED;
        transition = Some(FIND_OLD_NASTY_TRANSITION);
    }
    if contains(text, "old nasty") && stage >= NASTY_OFFERED {
        // The item exchange after this question has a separate receipt owner.
        if contains(text, "yes") {
            return Some(deferred(topic));
        }
        branches.push("line-99");
        next = Some(Topic::Woblin(2));
    }
    if contains(text, "yes") && next == Some(Topic::Woblin(2)) {
        return Some(deferred(topic));
    }
    (!branches.is_empty()).then_some(Choice {
        topic: next,
        branches,
        transition,
        deferred: false,
    })
}

fn jerom(text: &str, topic: Option<Topic>, tracks: &BTreeMap<String, i64>) -> Option<Choice> {
    // jerom.lua:67-84; necklace exchange is intentionally not a state-only transition.
    if contains(text, "mission") || contains(text, "quest") {
        return match tracks.get(TROLL).copied().unwrap_or(0) {
            stage if stage < STARTED => Some(choice(Some(Topic::Jerom), "line-69", None)),
            NECKLACE_READY => Some(deferred(topic)),
            _ => None,
        };
    }
    (contains(text, "yes") && topic == Some(Topic::Jerom))
        .then(|| choice(None, "line-82", Some(START_TRANSITION)))
}

fn queen(text: &str, topic: Option<Topic>, tracks: &BTreeMap<String, i64>) -> Option<Choice> {
    // the_queen_of_the_banshees.lua:62-72,89-136. Six independent confirmations;
    // "seventh seal" is an offer, never evidence that the six flags are set.
    if contains(text, "seventh seal") {
        return Some(choice(Some(Topic::Queen(1)), "line-63", None));
    }
    if contains(text, "kiss") && topic == Some(Topic::Queen(7)) {
        return Some(if value(tracks, BANSHEE, LAST_SEAL_TRACK) < STARTED {
            choice(Some(Topic::Queen(8)), "line-67", None)
        } else {
            choice(topic, "line-70", None)
        });
    }
    let Some(Topic::Queen(number)) = topic else {
        return None;
    };
    if contains(text, "yes") && number == 8 {
        return Some(deferred(topic));
    }
    if contains(text, "yes") && (1..=SEALS.len()).contains(&usize::from(number)) {
        let [flag, accepted, refused] = SEALS[usize::from(number - 1)];
        return Some(if value(tracks, BANSHEE, flag) == STARTED {
            choice(Some(Topic::Queen(number + 1)), accepted, None)
        } else {
            choice(None, refused, None)
        });
    }
    if contains(text, "no") && (1..=8).contains(&number) {
        // The donor does not clear its topic on "no" (lines170-175).
        return Some(choice(
            topic,
            if number == 8 { "line-174" } else { "line-172" },
            None,
        ));
    }
    None
}

/// Reward rows share the donor's ordered keyword matching and static vetoes.
pub fn rottin_keyword(text: &str) -> Option<&'static str> {
    if static_keyword_intercepts(ROTTIN, text) || super::quests_2_focus::intercepts(text) {
        return None;
    }
    ["mission", "yes", "no", "task", "lucky charms", "repairs"]
        .into_iter()
        .find(|keyword| contains(text, keyword))
}

fn rottin(text: &str, topic: Option<Topic>, tracks: &BTreeMap<String, i64>) -> Option<Choice> {
    // The shared reward router runs the value-bearing branches before these replies.
    if contains(text, "mission") {
        return Some(match value(tracks, ROTTIN_STATE, QUESTLINE_TRACK) {
            stage if stage < ROTTIN_STARTED => choice(Some(Topic::Rottin(1)), "line-91", None),
            ROTTIN_STARTED => choice(Some(Topic::Rottin(3)), "line-94", None),
            LUCKY_UNLOCKED => choice(Some(Topic::Rottin(4)), "line-98", None),
            DISREPAIR => choice(Some(Topic::Rottin(5)), "line-107", None),
            REPAIRS_UNLOCKED => choice(Some(Topic::Rottin(6)), "line-111", None),
            ROTTIN_DONE => deferred(topic),
            _ => choice(None, "line-141", None),
        });
    }
    if contains(text, "yes") {
        let Some(Topic::Rottin(number)) = topic else {
            return None;
        };
        return Some(match number {
            1 => choice(Some(Topic::Rottin(2)), "line-149", None),
            4 => choice(None, "line-175", Some(START_DISREPAIR_TRANSITION)),
            5 if tracks.get(ROTTIN_WALLCOUNT).copied().unwrap_or(0) < WALL_TARGET => {
                choice(None, "line-192", None)
            }
            12 if tracks.get(ROTTIN_WALLCOUNT).copied().unwrap_or(0) < WALL_TARGET => {
                choice(None, "line-289", None)
            }
            6 => choice(Some(Topic::Rottin(7)), "line-197", None),
            2 | 3 | 5 | 7 | 9 | 10 | 11 | 12 => deferred(topic),
            _ => return None,
        });
    }
    if contains(text, "no") {
        let Some(Topic::Rottin(number)) = topic else {
            return None;
        };
        return match number {
            1 => Some(choice(Some(Topic::Rottin(2)), "line-297", None)),
            3 => Some(choice(None, "line-304", None)),
            4 => Some(choice(None, "line-307", None)),
            5 => Some(choice(None, "line-310", None)),
            6 | 7 | 9 | 11 => Some(choice(None, "line-313", None)),
            _ => None,
        };
    }
    if contains(text, "task") {
        return Some(match value(tracks, ROTTIN_STATE, QUESTLINE_TRACK) {
            stage if stage >= REPAIRS_UNLOCKED => choice(Some(Topic::Rottin(8)), "line-330", None),
            stage if stage >= LUCKY_UNLOCKED => choice(Some(Topic::Rottin(8)), "line-333", None),
            _ => choice(None, "line-336", None),
        });
    }
    if topic == Some(Topic::Rottin(8)) {
        let stage = value(tracks, ROTTIN_STATE, QUESTLINE_TRACK);
        let cooling_down = |track| {
            tracks.get(track).is_some_and(|&last_payout| {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()
                    .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())
                    .unwrap_or(0);
                last_payout > 0 && now.saturating_sub(last_payout) <= REPEAT_TASK_COOLDOWN_SECONDS
            })
        };
        if stage >= LUCKY_UNLOCKED && contains(text, "lucky charms") {
            return Some(if cooling_down(LUCKY_LOOP_COOLDOWN) {
                deferred(None)
            } else if value(tracks, ROTTIN_STATE, TASK01_TRACK) == STARTED {
                choice(Some(Topic::Rottin(10)), "line-345", None)
            } else {
                choice(Some(Topic::Rottin(9)), "line-348", None)
            });
        }
        if stage >= REPAIRS_UNLOCKED && contains(text, "repairs") {
            return Some(if cooling_down(HANDYMAN_COOLDOWN) {
                deferred(None)
            } else if value(tracks, ROTTIN_STATE, TASK02_TRACK) == STARTED {
                choice(Some(Topic::Rottin(12)), "line-357", None)
            } else {
                choice(Some(Topic::Rottin(11)), "line-360", None)
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::mechanic_facts::expected;

    #[test]
    fn morris_rejects_repeated_offer_words_and_tracks() -> Result<(), String> {
        let (name, source) = R4_CLASSIC_TALK.first().ok_or("missing Morris rows")?;
        parse(&[(*name, *source)])?;
        for field in ["word", "track"] {
            let mut document: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            let rows = &mut document["rows"];
            rows[1]["offer"][field] = rows[0]["offer"][field].clone();
            let changed = document.to_string();
            assert!(
                parse(&[(*name, &changed)])
                    .is_err_and(|error| error.contains("invalid Morris offer"))
            );
        }
        Ok(())
    }

    #[test]
    fn rottin_repeat_offers_respect_the_persisted_cooldowns() -> Result<(), String> {
        for (keyword, cooldown, offer) in [
            ("lucky charms", LUCKY_LOOP_COOLDOWN, 9),
            ("repairs", HANDYMAN_COOLDOWN, 11),
        ] {
            let mut tracks = BTreeMap::from([(format!("{ROTTIN_STATE}questline"), 4)]);
            let topic = Some(Topic::Rottin(8));
            tracks.insert(cooldown.into(), i64::MAX);
            let refused = choose(ROTTIN, keyword, topic, &tracks).ok_or("missing refusal")?;
            assert!(refused.deferred);
            assert_eq!(refused.topic, None);
            tracks.insert(cooldown.into(), 1);
            let offered = choose(ROTTIN, keyword, topic, &tracks).ok_or("missing offer")?;
            assert_eq!(offered.topic, Some(Topic::Rottin(offer)));
        }
        Ok(())
    }

    #[test]
    fn source_static_keywords_preempt_classic_quest_transitions_and_topics() {
        // Crystal npc_handler.lua:446-451 calls the default callback only after
        // KeywordHandler declines. These earlier StdModule.say nodes keep the
        // existing topic and never accept the embedded quest confirmation.
        let tracks = BTreeMap::from([
            (format!("{DAWN}the_dorm_key"), 1),
            (format!("{BANSHEE}fourth_seal"), 1),
        ]);
        for (npc, text, topic) in [
            (MORRIS, "yes job", Some(Topic::Morris(1))),
            (MORRIS, "yes myjob", Some(Topic::Morris(1))),
            (MORRIS, "amulet quest", None),
            (WOBLIN, "reward help", Some(Topic::Woblin(1))),
            (WOBLIN, "precious key", None),
            (JEROM, "yes deer", Some(Topic::Jerom)),
            (JEROM, "mission revenge", None),
            (QUEEN, "yes name", Some(Topic::Queen(1))),
            (QUEEN, "seventh seal last", None),
        ] {
            assert!(
                choose(npc, text, topic, &tracks).is_none(),
                "earlier source StdModule.say must preempt {npc}: {text}"
            );
        }
    }

    #[test]
    fn source_focus_words_preempt_all_classic_quest_confirmations() {
        // Crystal modules.lua:5-8,286-310,361-387; every NPC registers
        // FocusModule before CALLBACK_MESSAGE_DEFAULT can receive a message.
        let tracks = BTreeMap::from([
            (format!("{DAWN}the_dorm_key"), 1),
            (format!("{BANSHEE}fourth_seal"), 1),
            (format!("{ROTTIN_STATE}questline"), 2),
        ]);
        for (npc, confirmation, topic) in [
            (MORRIS, "yes", Some(Topic::Morris(1))),
            (WOBLIN, "reward", Some(Topic::Woblin(1))),
            (JEROM, "yes", Some(Topic::Jerom)),
            (QUEEN, "yes", Some(Topic::Queen(1))),
            (ROTTIN, "yes", Some(Topic::Rottin(4))),
        ] {
            for word in ["hi", "hello", "bye", "farewell", "trade", "offers"] {
                let text = format!("{confirmation} {word}");
                assert!(
                    choose(npc, &text, topic, &tracks).is_none(),
                    "source FocusModule must preempt {npc}: {text}"
                );
            }
        }
    }

    #[test]
    fn source_preemption_preserves_ordered_multiword_nodes_and_focus_vetoes() -> Result<(), String>
    {
        let tracks = BTreeMap::from([
            (format!("{DAWN}the_dorm_key"), 1),
            (format!("{ROTTIN_STATE}questline"), 2),
        ]);
        // Woblin.lua:136 has one ordered, all-words node, not two aliases;
        // keyword_handler.lua:57-68 compares the first occurrence of each word.
        assert!(
            choose(
                WOBLIN,
                "reward dwarf dwarves",
                Some(Topic::Woblin(1)),
                &tracks
            )
            .is_none()
        );
        for text in ["reward dwarf", "reward dwarves dwarf"] {
            let chosen = choose(WOBLIN, text, Some(Topic::Woblin(1)), &tracks)
                .ok_or("unordered or incomplete keyword must fall through")?;
            assert_eq!(chosen.transition, Some(expected::FIND_OLD_NASTY));
        }
        for text in ["yes high", "yes +hi", "yes hi+", "yes hi xhi"] {
            let chosen = choose(ROTTIN, text, Some(Topic::Rottin(4)), &tracks)
                .ok_or("donor FocusModule boundary veto must fall through")?;
            assert_eq!(chosen.transition, Some(expected::START_DISREPAIR));
        }
        Ok(())
    }

    #[test]
    fn deferred_rewards_and_final_teleport_cannot_become_state_only_successes() -> Result<(), String>
    {
        let tracks = BTreeMap::from([
            (format!("{DAWN}the_lost_amulet"), 2),
            (format!("{DAWN}the_rare_herb"), 2),
            (format!("{DAWN}torn_log_book"), 1),
            (format!("{DAWN}the_stolen_log_book"), 1),
            (TROLL.into(), 2),
            (ROTTIN_WALLCOUNT.into(), 6),
        ]);
        for (npc, text, topic) in [
            (MORRIS, "amulet", None),
            (MORRIS, "herbs", None),
            (MORRIS, "log book", None),
            (MORRIS, "yes", Some(Topic::Morris(5))),
            (WOBLIN, "yes", Some(Topic::Woblin(2))),
            (JEROM, "mission", None),
            (QUEEN, "yes", Some(Topic::Queen(8))),
            (ROTTIN, "yes", Some(Topic::Rottin(2))),
            (ROTTIN, "yes", Some(Topic::Rottin(5))),
        ] {
            let step = choose(npc, text, topic, &tracks).ok_or("explicit refusal")?;
            assert!(step.deferred);
            assert!(step.transition.is_none());
            assert!(step.branches.is_empty());
        }
        Ok(())
    }

    #[test]
    fn rottin_disrepair_requires_its_exact_offer_and_cannot_give_ribbons_as_flags()
    -> Result<(), String> {
        let tracks = BTreeMap::from([(format!("{ROTTIN_STATE}questline"), 2)]);
        let offered = choose(ROTTIN, "mission", None, &tracks).ok_or("disrepair offer")?;
        assert_eq!(offered.topic, Some(Topic::Rottin(4)));
        assert_eq!(offered.branches, ["line-98"]);
        let accepted = choose(ROTTIN, "yes", offered.topic, &tracks).ok_or("disrepair start")?;
        assert_eq!(accepted.transition, Some(expected::START_DISREPAIR));
        assert!(!accepted.deferred);
        assert!(choose(ROTTIN, "yes", Some(Topic::Morris(4)), &tracks).is_none());
        let declined = choose(ROTTIN, "no", offered.topic, &tracks).ok_or("decline")?;
        assert_eq!(declined.branches, ["line-307"]);
        assert!(declined.transition.is_none());
        Ok(())
    }

    #[test]
    fn donor_keyword_veto_and_precedence_are_preserved() -> Result<(), String> {
        let tracks = BTreeMap::new();
        assert!(choose(MORRIS, "myamulet", None, &tracks).is_none());
        assert!(choose(MORRIS, "amulet myamulet", None, &tracks).is_none());
        let ask = choose(MORRIS, "amulet yes", Some(Topic::Morris(3)), &tracks).ok_or("offer")?;
        assert_eq!(ask.topic, Some(Topic::Morris(1)));
        assert!(ask.transition.is_none());
        assert!(choose(MORRIS, "yes", Some(Topic::Jerom), &tracks).is_none());
        Ok(())
    }

    #[test]
    fn woblin_independent_ifs_keep_both_replies_and_one_transition() -> Result<(), String> {
        let tracks = BTreeMap::from([(format!("{DAWN}the_dorm_key"), 1)]);
        let step = choose(WOBLIN, "precious reward", None, &tracks).ok_or("Woblin")?;
        assert_eq!(step.branches, ["line-69", "line-86"]);
        assert_eq!(step.topic, None);
        assert_eq!(step.transition, Some(expected::FIND_OLD_NASTY));
        Ok(())
    }

    #[test]
    fn queen_checks_each_seal_in_donor_order_and_does_not_grant_access() -> Result<(), String> {
        let mut tracks = BTreeMap::new();
        let refused = choose(QUEEN, "yes", Some(Topic::Queen(1)), &tracks).ok_or("refusal")?;
        assert_eq!(refused.branches, ["line-94"]);
        assert_eq!(refused.topic, None);
        let order = [
            "fourth_seal",
            "first_seal",
            "second_seal",
            "third_seal",
            "fifth_seal",
            "sixth_seal",
        ];
        for (index, flag) in order.into_iter().enumerate() {
            tracks.insert(format!("{BANSHEE}{flag}"), 1);
            let step =
                choose(QUEEN, "yes", Some(Topic::Queen(index as u8 + 1)), &tracks).ok_or("seal")?;
            assert_eq!(step.topic, Some(Topic::Queen(index as u8 + 2)));
            assert!(step.transition.is_none());
        }
        assert!(choose(QUEEN, "kiss", None, &tracks).is_none());
        let deferred = choose(QUEEN, "yes", Some(Topic::Queen(8)), &tracks)
            .ok_or("explicit deferred final teleport")?;
        assert!(deferred.deferred);
        assert!(deferred.branches.is_empty());
        assert!(deferred.transition.is_none());
        Ok(())
    }
}
