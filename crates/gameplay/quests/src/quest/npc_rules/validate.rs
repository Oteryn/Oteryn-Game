use std::collections::{BTreeMap, BTreeSet};

use super::{
    MAX_NPC_EFFECTS, NPC_RULES, NpcComparison, NpcRuleCatalog, NpcRuleEffect, NpcRuleError,
    NpcRuleGuard, NpcRuleTrigger, SOURCE_PIN, keyword,
};
use crate::quest::valid_quest_key;

fn invalid(detail: impl Into<String>) -> NpcRuleError {
    NpcRuleError::Invalid(detail.into())
}

fn sources(sources: &[String], quest: &str) -> bool {
    !sources.is_empty()
        && sources.iter().all(|source| {
            source
                .strip_prefix(SOURCE_PIN)
                .or_else(|| {
                    source
                        .strip_prefix("https://tibia.fandom.com/wiki/")
                        .filter(|s| {
                            s.split_once("/Spoiler:").is_some_and(|(page, _)| {
                                quest
                                    .strip_prefix("oteryn:quest.")
                                    .is_some_and(|key| page.eq_ignore_ascii_case(key))
                            })
                        })
                })
                .or_else(|| {
                    source
                        .strip_prefix("crystal:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:")
                        .filter(|reference| {
                            quest == NPC_RULES.marlin
                                && reference.starts_with("data-global/npc/pemaret.lua:")
                        })
                })
                .or_else(|| super::hidden_threats::reference(quest, source))
                .or_else(|| super::questpc2_albinius_source::reference(quest, source))
                .or_else(|| super::questpc2_oldrak_source::reference(quest, source))
                .or_else(|| super::questpc2_gerimor_source::reference(quest, source))
                .or_else(|| super::questpc2_gnomus_source::reference(quest, source))
                .or_else(|| super::questpc2_henricus_source::reference(quest, source))
                .is_some_and(|reference| {
                    reference
                        .rsplit_once(':')
                        .is_some_and(|(path, line)| !path.is_empty() && source_lines(line))
                })
        })
}

fn source_lines(line: &str) -> bool {
    if let Some((first, last)) = line.split_once('-') {
        return first
            .parse::<u32>()
            .is_ok_and(|first| first > 0 && last.parse::<u32>().is_ok_and(|last| last >= first));
    }
    line.parse::<u32>().is_ok_and(|number| number > 0)
}

fn comparison(op: NpcComparison, value: i64, maximum: Option<i64>) -> bool {
    match op {
        NpcComparison::Between => maximum.is_some_and(|high| value <= high),
        _ => maximum.is_none(),
    }
}

fn program_sources(sources_list: &[String], schema: u32, quest: &str) -> bool {
    if schema == 1 {
        return sources(sources_list, quest);
    }
    let Some(name) = quest.strip_prefix(NPC_RULES.authored) else {
        return false;
    };
    let marker = format!(
        "oteryn-authored:chosen-recipe:{}:authored-r1",
        name.replace('_', "-")
    );
    schema == 2
        && sources_list.iter().any(|source| source == &marker)
        && sources_list.iter().all(|source| {
            source == &marker
                || source
                    .strip_prefix("https://tibia.fandom.com/")
                    .is_some_and(|tail| !tail.is_empty())
        })
}

pub(super) fn catalogue(catalogue: &NpcRuleCatalog) -> Result<(), NpcRuleError> {
    let mut quests = BTreeSet::new();
    let mut keys = BTreeSet::new();
    let custody = super::programmes::custody().map_err(NpcRuleError::Invalid)?;
    for program in &catalogue.programs {
        let document = &program.document;
        if document.quest == super::questpc2_albinius_source::QUEST
            && !super::questpc2_albinius_source::custody(document)
        {
            return Err(invalid("Albinius source custody"));
        }
        if document.quest == super::questpc2_gerimor_source::QUEST
            && !super::questpc2_gerimor_source::custody(document)
        {
            return Err(invalid("Gerimor source custody"));
        }
        if document.quest == super::questpc2_gnomus_source::QUEST
            && !super::questpc2_gnomus_source::custody(document)
            && !super::questpc2_gnomus_source::legacy_custody(document)
            && !super::questpc2_gnomus_source::subterranean_custody(document)
        {
            return Err(invalid("Gnomus source custody"));
        }
        if document.quest == super::questpc2_henricus_source::QUEST
            && !super::questpc2_henricus_source::custody(document)
        {
            return Err(invalid("Henricus source custody"));
        }
        if document.quest == super::questpc2_oldrak_source::QUEST
            && !super::questpc2_oldrak_source::custody(document)
        {
            return Err(invalid("Oldrak source custody"));
        }
        if !matches!(document.schema, 1 | 2)
            || (document.schema == 2 && !document.quest.starts_with(NPC_RULES.authored))
            || !valid_quest_key(&document.quest)
            || !quests.insert(document.program_key.as_ref().unwrap_or(&document.quest))
            || document
                .program_key
                .as_ref()
                .is_some_and(|key| !valid_quest_key(key))
            || document.rules.len() > 4096
            || document.tracks.len() > 4096
        {
            return Err(invalid("invalid NPC program schema, identity or size"));
        }
        if let Some(row) = custody.iter().find(|row| row.refuses(document)) {
            return Err(invalid(row.refusal.as_str()));
        }
        if !super::hidden_threats::custody(document) {
            return Err(invalid("Corym source custody"));
        }
        let mut tracks = BTreeMap::new();
        for track in &document.tracks {
            if !valid_quest_key(&track.key)
                || track.quest != document.quest
                || !(track.min..=track.max).contains(&track.initial)
                || !program_sources(&track.sources, document.schema, &document.quest)
                || tracks.insert(&track.key, track).is_some()
            {
                return Err(invalid(format!("invalid NPC track: {}", track.key)));
            }
        }
        for file in &document.source_files {
            if file.path.is_empty()
                || (file.revision != "201189f871d23597b82caf88fd611454a2ddefb8"
                    && !super::questpc2_oldrak_source::custody(document)
                    && !super::questpc2_albinius_source::custody(document)
                    && !super::questpc2_gerimor_source::custody(document)
                    && !super::questpc2_gnomus_source::custody(document)
                    && !super::questpc2_henricus_source::custody(document)
                    && !super::hidden_threats::file_is_pinned(
                        &document.quest,
                        &file.path,
                        &file.revision,
                        &file.sha256,
                    )
                    && !(document.quest == NPC_RULES.marlin
                        && file.revision == "9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d"
                        && file.path == "data-global/npc/pemaret.lua"
                        && file.sha256
                            == "7860edb917cf36e43f2f675b9a2f9b8bbbc0821051ef20e4a9443cf04649489c"))
                || file.sha256.len() != 64
                || !file.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                return Err(invalid("invalid source file custody"));
            }
        }
        let scoped = document.rules.iter().any(|rule| {
            rule.effects
                .iter()
                .any(|effect| matches!(effect, NpcRuleEffect::CompleteSource { .. }))
        });
        if scoped && document.rules.iter().any(|rule| rule.completes) {
            return Err(invalid("source saga cannot close a canonical quest"));
        }
        for rule in &document.rules {
            if !valid_quest_key(&rule.key)
                || !keys.insert(&rule.key)
                || rule
                    .answer
                    .as_ref()
                    .is_some_and(|a| !a.valid(rule, document))
                || rule.quest != document.quest
                || !valid_quest_key(&rule.npc)
                || !rule.npc.starts_with("oteryn:npc.")
                || !program_sources(&rule.sources, document.schema, &document.quest)
                || rule.effects.len() > MAX_NPC_EFFECTS
                || rule.guards.len() > 128
                || rule.topics.as_ref().is_some_and(|topics| {
                    topics.is_empty() || topics.iter().any(|topic| *topic < 0)
                })
                || (rule.trigger == NpcRuleTrigger::Say
                    && rule.keywords.is_empty()
                    && !rule.any_message
                    && !rule.match_player_name)
                || (rule.match_player_name
                    && (rule.trigger != NpcRuleTrigger::Say
                        || !rule.keywords.is_empty()
                        || rule.any_message))
                || [&rule.reply_count_track, &rule.reply_remaining_track]
                    .into_iter()
                    .flatten()
                    .any(|track| !tracks.contains_key(track))
                || rule.reply.len() > 32
                || rule
                    .reply
                    .iter()
                    .any(|line| line.is_empty() || line.len() > 2048 || line.contains('\0'))
                || rule
                    .inventory_failure_reply
                    .iter()
                    .any(|line| line.is_empty())
            {
                return Err(invalid(format!("invalid NPC rule: {}", rule.key)));
            }
            for word in &rule.keywords {
                keyword::validate(word, rule.keyword_mode)?;
            }
            // Exclusions represent the donor's preceding MsgContains branches,
            // independently of this rule's exact/substring selector.
            for word in &rule.exclude_keywords {
                keyword::validate(word, super::NpcKeywordMode::MsgContains)?;
            }
            for guard in &rule.guards {
                let valid = match guard {
                    NpcRuleGuard::Storage {
                        track,
                        op,
                        value,
                        maximum,
                    } => valid_quest_key(track) && comparison(*op, *value, *maximum),
                    NpcRuleGuard::StorageTime { track, op, .. } => {
                        valid_quest_key(track) && *op != NpcComparison::Between
                    }
                    NpcRuleGuard::Item {
                        item, count, op, ..
                    } => valid_quest_key(item) && *count > 0 && *op != NpcComparison::Between,
                    NpcRuleGuard::ItemTotal {
                        items: [first, second],
                        minimum,
                    } => {
                        first != second
                            && valid_quest_key(first)
                            && valid_quest_key(second)
                            && (1..=100).contains(minimum)
                    }
                    NpcRuleGuard::Money { amount, .. } => *amount > 0,
                    NpcRuleGuard::Equipped { slot, item } => {
                        valid_quest_key(item)
                            && [
                                "head", "armor", "legs", "feet", "left", "right", "necklace",
                                "ring", "ammo", "backpack",
                            ]
                            .contains(&slot.as_str())
                    }
                    NpcRuleGuard::Level { op, value } => {
                        *value >= 0 && *op != NpcComparison::Between
                    }
                    NpcRuleGuard::HourlyWindow {
                        start_minute,
                        end_minute,
                    } => *start_minute < 60 && *end_minute < 60 && start_minute != end_minute,
                    NpcRuleGuard::CalendarMonth { value } => (1..=12).contains(value),
                    NpcRuleGuard::CalendarWindow {
                        start_month,
                        start_day,
                        end_month,
                        end_day,
                        ..
                    } => {
                        super::calendar::valid_date(*start_month, *start_day)
                            && super::calendar::valid_date(*end_month, *end_day)
                    }
                    NpcRuleGuard::Vocation { value } => valid_quest_key(value),
                    NpcRuleGuard::Premium { .. } => true,
                    NpcRuleGuard::Sex { value } => *value <= 1,
                    NpcRuleGuard::CyclopediaAreas { areas, minimum } => {
                        (1..=areas.len()).contains(minimum)
                            && areas.len() <= 512
                            && areas.iter().all(|id| (1..=1024).contains(id))
                            && areas.windows(2).all(|ids| ids[0] < ids[1])
                    }
                    NpcRuleGuard::Outfit { look_type, addon } => *look_type > 0 && *addon <= 3,
                };
                if !valid {
                    return Err(invalid(format!("invalid guard in {}", rule.key)));
                }
            }
            for effect in &rule.effects {
                let valid = match effect {
                    NpcRuleEffect::GnomallyRenown { action } => {
                        document.quest == NPC_RULES.bigfoot
                            && rule.npc == NPC_RULES.gnomally
                            && rule.key
                                == format!("{}{action:?}", NPC_RULES.renown_prefix)
                                    .to_ascii_lowercase()
                    }
                    NpcRuleEffect::BigfootMatchmakerTarget => {
                        document.quest == NPC_RULES.bigfoot
                            && tracks
                                .keys()
                                .any(|key| key.as_str() == NPC_RULES.matchmaker)
                    }
                    NpcRuleEffect::BigfootSoulMelody => {
                        document.quest == NPC_RULES.bigfoot
                            && (1..=NPC_RULES.notes).all(|tone| {
                                tracks.contains_key(&super::evaluate::soul_melody_track(tone))
                            })
                    }
                    NpcRuleEffect::CompleteSource { track } => {
                        let prefix = format!(
                            "{}{}/",
                            NPC_RULES.completion_prefix,
                            document
                                .quest
                                .strip_prefix(NPC_RULES.quest_prefix)
                                .unwrap_or("")
                        );
                        track
                            .strip_prefix(&prefix)
                            .is_some_and(|scope| !scope.is_empty() && !scope.contains('/'))
                            && tracks.get(track).is_some_and(|definition| {
                                definition.initial == 0
                                    && definition.min == 0
                                    && definition.max == 1
                            })
                    }
                    NpcRuleEffect::Set { track, value } => {
                        tracks.get(track).is_some_and(|definition| {
                            (definition.min..=definition.max).contains(value)
                        })
                    }
                    NpcRuleEffect::Add { track, .. } => tracks.contains_key(track),
                    NpcRuleEffect::SetNowPlus { track, value } => {
                        tracks.contains_key(track) && *value >= 0
                    }
                    NpcRuleEffect::SetTopic { value } => *value >= 0,
                    NpcRuleEffect::TakeItem { item, count, .. }
                    | NpcRuleEffect::GiveItem { item, count, .. } => {
                        valid_quest_key(item) && *count > 0
                    }
                    NpcRuleEffect::TakeAllItems {
                        items: [first, second],
                    } => first != second && valid_quest_key(first) && valid_quest_key(second),
                    NpcRuleEffect::TakeMoney { amount, .. }
                    | NpcRuleEffect::GiveMoney { amount, .. } => *amount > 0,
                    NpcRuleEffect::DamagePlayer {
                        amount,
                        tutorial_hint,
                    } => {
                        *amount > 0
                            && *tutorial_hint != Some(0)
                            && !rule.continue_matching
                            && rule
                                .effects
                                .iter()
                                .filter(|effect| {
                                    matches!(effect, NpcRuleEffect::DamagePlayer { .. })
                                })
                                .count()
                                == 1
                            && !rule
                                .effects
                                .iter()
                                .any(|effect| matches!(effect, NpcRuleEffect::Teleport { .. }))
                    }
                    NpcRuleEffect::Experience { amount } => *amount > 0 && *amount <= 100_000_000,
                    NpcRuleEffect::Achievement { name } => !name.is_empty() && name.len() <= 256,
                    NpcRuleEffect::Outfit { look_type, addon }
                    | NpcRuleEffect::OutfitAddon { look_type, addon } => {
                        *look_type > 0 && *addon <= 3
                    }
                    NpcRuleEffect::Teleport { position }
                    | NpcRuleEffect::MapMark { position, .. } => {
                        (0..=65535).contains(&position.x)
                            && (0..=65535).contains(&position.y)
                            && (-15..=0).contains(&position.floor)
                    }
                    NpcRuleEffect::MagicEffect { effect } => effect.starts_with("CONST_ME_"),
                    NpcRuleEffect::EndConversation { delay_ms } => *delay_ms <= 60_000,
                };
                if !valid {
                    return Err(invalid(format!(
                        "invalid or foreign effect in {}",
                        rule.key
                    )));
                }
            }
        }
    }
    Ok(())
}
