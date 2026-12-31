use super::NPC_RULES;
use std::collections::{BTreeMap, BTreeSet};

use super::{
    MAX_NPC_EFFECTS, MAX_NPC_TRACK_CHANGES, NpcInventorySnapshot, NpcItemKey, NpcKeywordMode,
    NpcRule, NpcRuleCatalog, NpcRuleEffect, NpcRuleError, NpcRuleGuard, NpcRuleInput, NpcRulePlan,
    NpcRuleProgram, NpcTrackChange, NpcTrackDefinition, keyword,
};

#[path = "delivery.rs"]
mod delivery;
#[path = "renown.rs"]
mod renown;

/// `seconds` in words, as a waiting reply says them.
pub fn remaining_time(seconds: u64) -> String {
    let mut parts = Vec::new();
    for (unit, amount) in [
        ("day", seconds / 86_400),
        ("hour", seconds / 3600 % 24),
        ("minute", seconds / 60 % 60),
        ("second", seconds % 60),
    ] {
        if amount > 0 {
            let plural = if amount == 1 { "" } else { "s" };
            parts.push(format!("{amount} {unit}{plural}"));
        }
    }
    if parts.is_empty() {
        return "0 seconds".into();
    }
    parts.join(", ")
}

#[derive(Clone)]
struct Staged<'a> {
    definitions: BTreeMap<&'a str, &'a NpcTrackDefinition>,
    original: &'a BTreeMap<String, i64>,
    tracks: BTreeMap<String, i64>,
    observed: BTreeMap<String, i64>,
    changed: BTreeSet<String>,
    inventory: NpcInventorySnapshot,
    outfits: BTreeMap<u16, u8>,
    topic: i32,
}

impl<'a> Staged<'a> {
    fn new(program: &'a NpcRuleProgram, input: &'a NpcRuleInput<'_>) -> Self {
        Self {
            definitions: program
                .document
                .tracks
                .iter()
                .map(|track| (track.key.as_str(), track))
                .collect(),
            original: input.tracks,
            tracks: input.tracks.clone(),
            observed: BTreeMap::new(),
            changed: BTreeSet::new(),
            inventory: input.inventory.clone(),
            outfits: input.outfits.clone(),
            topic: input.topic,
        }
    }

    fn track(&mut self, key: &str) -> Result<i64, NpcRuleError> {
        let definition = self.definitions.get(key);
        let original = self
            .original
            .get(key)
            .copied()
            .or_else(|| definition.map(|track| track.initial))
            .ok_or_else(|| NpcRuleError::MissingTrack(key.to_owned()))?;
        // A source's absent sentinel is a read default, not permission to store
        // that value outside the native owner's range. Explicit rows stay strict.
        if self.original.contains_key(key)
            && definition.is_some_and(|track| !(track.min..=track.max).contains(&original))
        {
            return Err(NpcRuleError::Invalid(format!(
                "track outside bounds: {key}"
            )));
        }
        self.observed.entry(key.to_owned()).or_insert(original);
        Ok(crate::quest::spike_visits::observed(
            key,
            self.tracks.get(key).copied().unwrap_or(original),
        ))
    }

    fn set_track(&mut self, key: &str, value: i64) -> Result<(), NpcRuleError> {
        self.track(key)?;
        let definition = self
            .definitions
            .get(key)
            .ok_or_else(|| NpcRuleError::MissingTrack(key.to_owned()))?;
        let value = crate::quest::spike_visits::record(key, value);
        if !(definition.min..=definition.max).contains(&value) {
            return Err(NpcRuleError::Invalid(format!(
                "write outside bounds: {key}"
            )));
        }
        self.tracks.insert(key.to_owned(), value);
        self.changed.insert(key.to_owned());
        if self.changed.len() > MAX_NPC_TRACK_CHANGES {
            return Err(NpcRuleError::LimitExceeded);
        }
        Ok(())
    }

    fn guard(
        &mut self,
        guard: &NpcRuleGuard,
        input: &NpcRuleInput<'_>,
        completed_areas: Option<&std::collections::BTreeSet<u32>>,
    ) -> Result<bool, NpcRuleError> {
        Ok(match guard {
            NpcRuleGuard::Storage {
                track,
                op,
                value,
                maximum,
            } => op.holds(self.track(track)?, *value, *maximum),
            NpcRuleGuard::StorageTime {
                track,
                op,
                offset_seconds,
            } => {
                let threshold = input
                    .now_epoch_seconds
                    .checked_add(*offset_seconds)
                    .ok_or_else(|| NpcRuleError::Arithmetic("clock threshold".into()))?;
                op.holds(self.track(track)?, threshold, None)
            }
            NpcRuleGuard::Item {
                item,
                count,
                subtype,
                op,
            } => {
                let actual = i64::try_from(item_count(&self.inventory, item, *subtype)?)
                    .map_err(|_| NpcRuleError::Arithmetic("item count".into()))?;
                op.holds(actual, i64::from(*count), None)
            }
            NpcRuleGuard::ItemTotal {
                items: [first, second],
                minimum,
            } => {
                item_count(&self.inventory, first, None)?
                    + item_count(&self.inventory, second, None)?
                    >= u64::from(*minimum)
            }
            NpcRuleGuard::Money {
                amount,
                include_bank,
            } => money_available(&self.inventory, *include_bank)? >= *amount,
            NpcRuleGuard::Equipped { slot, item } => {
                self.inventory.equipped.get(slot) == Some(item)
            }
            NpcRuleGuard::Level { op, value } => op.holds(i64::from(input.level), *value, None),
            NpcRuleGuard::HourlyWindow {
                start_minute,
                end_minute,
            } => {
                let minute = input.now_epoch_seconds.div_euclid(60).rem_euclid(60);
                let (start, end) = (i64::from(*start_minute), i64::from(*end_minute));
                if start < end {
                    (start..end).contains(&minute)
                } else {
                    minute >= start || minute < end
                }
            }
            NpcRuleGuard::CalendarMonth { value } => input.calendar_month == *value,
            NpcRuleGuard::CalendarWindow {
                start_month,
                start_day,
                end_month,
                end_day,
                within,
            } => {
                super::calendar::within(
                    input.now_epoch_seconds,
                    (*start_month, *start_day),
                    (*end_month, *end_day),
                )? == *within
            }
            NpcRuleGuard::Vocation { value } => input.vocation == value,
            NpcRuleGuard::Premium { value } => input.premium_current == *value,
            NpcRuleGuard::Sex { value } => input.sex == *value,
            NpcRuleGuard::CyclopediaAreas { areas, minimum } => {
                completed_areas.is_some_and(|completed| {
                    areas
                        .iter()
                        .filter(|id| completed.contains(id))
                        .take(*minimum)
                        .count()
                        == *minimum
                })
            }
            NpcRuleGuard::Outfit { look_type, addon } => self
                .outfits
                .get(look_type)
                .is_some_and(|owned| *owned & *addon == *addon),
        })
    }

    /// `false` means an optional source removeItem failed and made no change.
    fn effect(&mut self, effect: &NpcRuleEffect, now: i64) -> Result<bool, NpcRuleError> {
        match effect {
            NpcRuleEffect::GnomallyRenown { .. }
            | NpcRuleEffect::BigfootMatchmakerTarget
            | NpcRuleEffect::BigfootSoulMelody
            | NpcRuleEffect::TakeAllItems { .. } => {
                return Err(NpcRuleError::MissingNativeResolution(
                    "unresolved native effect".into(),
                ));
            }
            NpcRuleEffect::CompleteSource { track } => self.set_track(track, 1)?,
            NpcRuleEffect::Set { track, value } => self.set_track(track, *value)?,
            NpcRuleEffect::Add { track, value } => {
                let result = self
                    .track(track)?
                    .checked_add(*value)
                    .ok_or_else(|| NpcRuleError::Arithmetic(track.to_owned()))?;
                self.set_track(track, result)?;
            }
            NpcRuleEffect::SetNowPlus { track, value } => {
                let result = now
                    .checked_add(*value)
                    .ok_or_else(|| NpcRuleError::Arithmetic(track.to_owned()))?;
                self.set_track(track, result)?;
            }
            NpcRuleEffect::SetTopic { value } => self.topic = *value,
            NpcRuleEffect::TakeItem {
                item,
                count,
                subtype,
                optional,
            } => {
                if item_count(&self.inventory, item, *subtype)? < u64::from(*count) {
                    if *optional {
                        return Ok(false);
                    }
                    return Err(NpcRuleError::MissingItems(item.to_owned()));
                }
                take_items(&mut self.inventory, item, *subtype, *count)?;
            }
            NpcRuleEffect::GiveItem {
                item,
                count,
                subtype,
            } => {
                let key = NpcItemKey {
                    item: item.to_owned(),
                    subtype: *subtype,
                };
                let entry = self.inventory.items.entry(key).or_default();
                *entry = entry
                    .checked_add(*count)
                    .ok_or_else(|| NpcRuleError::Arithmetic(item.to_owned()))?;
            }
            NpcRuleEffect::TakeMoney {
                amount,
                include_bank,
            } => {
                if money_available(&self.inventory, *include_bank)? < *amount {
                    return Err(NpcRuleError::MissingMoney);
                }
                // Crystal data/libs/functions/player.lua:201-227 spends the
                // inventory first, then debits only the remainder from the bank.
                let carried = self.inventory.money.min(*amount);
                self.inventory.money -= carried;
                self.inventory.bank -= amount - carried;
            }
            NpcRuleEffect::GiveMoney {
                amount,
                include_bank,
            } => {
                let destination = if *include_bank {
                    &mut self.inventory.bank
                } else {
                    &mut self.inventory.money
                };
                *destination = destination
                    .checked_add(*amount)
                    .ok_or_else(|| NpcRuleError::Arithmetic("money".into()))?;
            }
            NpcRuleEffect::Outfit { look_type, addon }
            | NpcRuleEffect::OutfitAddon { look_type, addon } => {
                *self.outfits.entry(*look_type).or_default() |= *addon;
            }
            NpcRuleEffect::DamagePlayer { .. }
            | NpcRuleEffect::Experience { .. }
            | NpcRuleEffect::Achievement { .. }
            | NpcRuleEffect::Teleport { .. }
            | NpcRuleEffect::MagicEffect { .. }
            | NpcRuleEffect::MapMark { .. }
            | NpcRuleEffect::EndConversation { .. } => {}
        }
        Ok(true)
    }
}

fn item_count(
    inventory: &NpcInventorySnapshot,
    item: &str,
    subtype: Option<u16>,
) -> Result<u64, NpcRuleError> {
    inventory
        .items
        .iter()
        .filter(|(key, _)| {
            key.item == item && subtype.is_none_or(|wanted| key.subtype == Some(wanted))
        })
        .try_fold(0_u64, |sum, (_, count)| {
            sum.checked_add(u64::from(*count))
                .ok_or_else(|| NpcRuleError::Arithmetic(item.to_owned()))
        })
}

fn take_items(
    inventory: &mut NpcInventorySnapshot,
    item: &str,
    subtype: Option<u16>,
    count: u32,
) -> Result<(), NpcRuleError> {
    let mut remaining = count;
    for (key, available) in &mut inventory.items {
        if key.item != item || subtype.is_some_and(|wanted| key.subtype != Some(wanted)) {
            continue;
        }
        let used = remaining.min(*available);
        *available -= used;
        remaining -= used;
        if remaining == 0 {
            return Ok(());
        }
    }
    Err(NpcRuleError::MissingItems(item.to_owned()))
}

fn money_available(
    inventory: &NpcInventorySnapshot,
    include_bank: bool,
) -> Result<u64, NpcRuleError> {
    inventory
        .money
        .checked_add(if include_bank { inventory.bank } else { 0 })
        .ok_or_else(|| NpcRuleError::Arithmetic("money balance".into()))
}

fn words_match(rule: &NpcRule, input: &NpcRuleInput<'_>) -> Result<bool, NpcRuleError> {
    for word in &rule.exclude_keywords {
        if keyword::matches(input.message, word, NpcKeywordMode::MsgContains)? {
            return Ok(false);
        }
    }
    if rule.match_player_name {
        return super::player_name::matches(input.message, input.player_name, rule.keyword_mode);
    }
    if rule.any_message || rule.keywords.is_empty() {
        return Ok(true);
    }
    for word in &rule.keywords {
        if keyword::matches(input.message, word, rule.keyword_mode)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether a rule of this NPC whose words can match `message` meets `needs`. The evaluator
/// proves the words before a guard or an effect, so `false` is exact for every topic and trigger.
/// A word error counts as a match; the evaluator reports it.
pub(super) fn reaches(
    catalogue: &NpcRuleCatalog,
    npc: &str,
    message: &str,
    needs: impl Fn(&NpcRule) -> bool,
) -> bool {
    let any = |words: &[String], mode| {
        words
            .iter()
            .any(|word| keyword::matches(message, word, mode).unwrap_or(true))
    };
    catalogue
        .programs
        .iter()
        .flat_map(|program| &program.document.rules)
        .filter(|rule| rule.npc == npc && needs(rule))
        .any(|rule| {
            let excluded = rule.exclude_keywords.iter().any(|word| {
                keyword::matches(message, word, NpcKeywordMode::MsgContains).unwrap_or(false)
            });
            !excluded
                && (rule.match_player_name
                    || rule.any_message
                    || rule.keywords.is_empty()
                    || any(&rule.keywords, rule.keyword_mode))
        })
}

pub(super) fn plan(
    catalogue: &NpcRuleCatalog,
    input: &NpcRuleInput<'_>,
    resolutions: &BTreeMap<String, Vec<NpcRuleEffect>>,
    storage_only: bool,
) -> Result<Option<NpcRulePlan>, NpcRuleError> {
    plan_inner(catalogue, input, resolutions, storage_only, false, None)
}

pub(super) fn plan_with_areas(
    catalogue: &NpcRuleCatalog,
    input: &NpcRuleInput<'_>,
    storage_only: bool,
    completed_areas: Option<&std::collections::BTreeSet<u32>>,
) -> Result<Option<NpcRulePlan>, NpcRuleError> {
    plan_inner(
        catalogue,
        input,
        &BTreeMap::new(),
        storage_only,
        false,
        completed_areas,
    )
}

pub(super) fn plan_teleport(
    catalogue: &NpcRuleCatalog,
    input: &NpcRuleInput<'_>,
) -> Result<Option<NpcRulePlan>, NpcRuleError> {
    plan_inner(catalogue, input, &BTreeMap::new(), true, true, None)
}

fn plan_inner(
    catalogue: &NpcRuleCatalog,
    input: &NpcRuleInput<'_>,
    resolutions: &BTreeMap<String, Vec<NpcRuleEffect>>,
    storage_only: bool,
    allow_teleport: bool,
    completed_areas: Option<&std::collections::BTreeSet<u32>>,
) -> Result<Option<NpcRulePlan>, NpcRuleError> {
    if input.topic < 0 || input.message.len() > 4096 || input.inventory.items.len() > 4096 {
        return Err(NpcRuleError::Invalid("invalid NPC input".into()));
    }
    for program in &catalogue.programs {
        if !program
            .document
            .rules
            .iter()
            .any(|rule| rule.npc == input.npc && rule.trigger == input.trigger)
        {
            continue;
        }
        let mut state = Staged::new(program, input);
        let mut selected_rule_keys = Vec::new();
        let mut reply = Vec::new();
        let mut effects = Vec::new();
        let mut completes = false;
        let mut inventory_failure_reply = Vec::new();
        for rule in &program.document.rules {
            if rule.npc != input.npc
                || rule.trigger != input.trigger
                || rule
                    .topics
                    .as_ref()
                    .is_some_and(|topics| !topics.contains(&state.topic))
                || !words_match(rule, input)?
            {
                continue;
            }
            if let Some(super::Answer::Check { track }) = &rule.answer {
                let index = state
                    .track(track)?
                    .checked_sub(1)
                    .and_then(|v| usize::try_from(v).ok());
                if !index
                    .and_then(|i| rule.keywords.get(i))
                    .is_some_and(|answer| answer.eq_ignore_ascii_case(input.message))
                {
                    continue;
                }
            }
            let mut eligible = true;
            for guard in &rule.guards {
                let cellar_inventory_guard = allow_teleport
                    && rule.quest == super::teleport::ANNUAL_AUTUMN_VINTAGE
                    && rule.npc == super::teleport::EMILIE
                    && matches!(guard, NpcRuleGuard::Item {
                        item, count: 3, subtype: None,
                        op: super::NpcComparison::Ge | super::NpcComparison::Lt,
                    } if item == super::teleport::WINTERBERRY_BUNCH);
                if storage_only
                    && !cellar_inventory_guard
                    && !matches!(
                        guard,
                        NpcRuleGuard::Storage { .. }
                            | NpcRuleGuard::StorageTime { .. }
                            | NpcRuleGuard::CalendarMonth { .. }
                            | NpcRuleGuard::Level { .. }
                            | NpcRuleGuard::Vocation { .. }
                            | NpcRuleGuard::Premium { .. }
                            | NpcRuleGuard::CalendarWindow { .. }
                            | NpcRuleGuard::CyclopediaAreas { .. }
                    )
                {
                    return Err(NpcRuleError::MissingNativeResolution(rule.key.clone()));
                }
                if !state.guard(guard, input, completed_areas)? {
                    eligible = false;
                    break;
                }
            }
            for effect in &rule.effects {
                if let NpcRuleEffect::CompleteSource { track } = effect
                    && state.track(track)? == 1
                {
                    eligible = false;
                }
            }
            if !eligible {
                continue;
            }
            let renown;
            let (rule_effects, rule_reply) =
                if let [NpcRuleEffect::GnomallyRenown { action }] = rule.effects.as_slice() {
                    let Some(resolved) =
                        renown::resolve(*action, rule, input, &mut state, storage_only)?
                    else {
                        continue;
                    };
                    renown = resolved;
                    (renown.0.as_slice(), renown.1.as_slice())
                } else {
                    (rule.effects.as_slice(), rule.reply.as_slice())
                };
            let (rule_effects, rule_reply) = if !storage_only && selected_rule_keys.is_empty() {
                delivery::resolve(rule, rule_effects, rule_reply, &state.inventory)?
            } else {
                (rule_effects, rule_reply)
            };
            // What a first rule that names a refusal line staged before its removal failed.
            let untouched = (selected_rule_keys.is_empty()
                && !rule.inventory_failure_reply.is_empty())
            .then(|| state.clone());
            let mut missing = false;
            'effects: for effect in rule_effects {
                // A receipt binds the first selected rule. The hit must come from
                // that rule so a locked reevaluation binds the same damage.
                if matches!(effect, NpcRuleEffect::DamagePlayer { .. })
                    && (allow_teleport || !selected_rule_keys.is_empty())
                {
                    return Err(NpcRuleError::MissingNativeResolution(rule.key.clone()));
                }
                if storage_only
                    && !(allow_teleport
                        && matches!(
                            effect,
                            NpcRuleEffect::Teleport { .. } | NpcRuleEffect::MagicEffect { .. }
                        ))
                    && !matches!(
                        effect,
                        NpcRuleEffect::CompleteSource { .. }
                            | NpcRuleEffect::Set { .. }
                            | NpcRuleEffect::Add { .. }
                            | NpcRuleEffect::SetNowPlus { .. }
                            | NpcRuleEffect::SetTopic { .. }
                            | NpcRuleEffect::EndConversation { .. }
                            | NpcRuleEffect::Experience { .. }
                            | NpcRuleEffect::DamagePlayer { .. }
                            | NpcRuleEffect::Achievement { .. }
                            | NpcRuleEffect::BigfootSoulMelody
                    )
                {
                    return Err(NpcRuleError::MissingNativeResolution(rule.key.clone()));
                }
                let all_items;
                let concrete = match effect {
                    NpcRuleEffect::TakeAllItems { items } => {
                        all_items = state
                            .inventory
                            .items
                            .iter()
                            .filter(|(key, count)| items.contains(&key.item) && **count > 0)
                            .map(|(key, count)| NpcRuleEffect::TakeItem {
                                item: key.item.clone(),
                                count: *count,
                                subtype: key.subtype,
                                optional: false,
                            })
                            .collect::<Vec<_>>();
                        all_items.as_slice()
                    }
                    NpcRuleEffect::BigfootMatchmakerTarget | NpcRuleEffect::BigfootSoulMelody => {
                        resolve_native(effect, &rule.key, resolutions)?
                    }
                    _ => std::slice::from_ref(effect),
                };
                for effect in concrete {
                    let applied = match state.effect(effect, input.now_epoch_seconds) {
                        Err(NpcRuleError::MissingItems(_) | NpcRuleError::MissingMoney)
                            if untouched.is_some() =>
                        {
                            missing = true;
                            break 'effects;
                        }
                        applied => applied?,
                    };
                    if applied {
                        effects.push(effect.clone());
                        if effects.len() > MAX_NPC_EFFECTS {
                            return Err(NpcRuleError::LimitExceeded);
                        }
                    }
                }
            }
            if missing && let Some(before) = untouched {
                // The donor answers, takes nothing and closes the question.
                state = before;
                state.topic = 0;
                effects.clear();
                selected_rule_keys.push(rule.key.clone());
                reply.clone_from(&rule.inventory_failure_reply);
                break;
            }
            completes |= rule.completes;
            selected_rule_keys.push(rule.key.clone());
            let first_line = reply.len();
            reply.extend_from_slice(rule_reply);
            if let Some(track) = &rule.reply_count_track {
                let count = state.track(track)?.to_string();
                for line in &mut reply[first_line..] {
                    *line = line.replace("$count", &count);
                }
            }
            if let Some(track) = &rule.reply_remaining_track {
                let deadline = state.track(track)?;
                let duration = remaining_time(
                    deadline
                        .max(input.now_epoch_seconds)
                        .abs_diff(input.now_epoch_seconds),
                );
                for line in &mut reply[first_line..] {
                    *line = line.replace("$remaining", &duration);
                }
            }
            if reply.len() > 32 {
                return Err(NpcRuleError::LimitExceeded);
            }
            if !rule.inventory_failure_reply.is_empty() {
                inventory_failure_reply.clone_from(&rule.inventory_failure_reply);
            }
            if !rule.continue_matching {
                break;
            }
        }
        if selected_rule_keys.is_empty() {
            continue;
        }
        let mut track_changes = Vec::with_capacity(state.changed.len());
        for key in &state.changed {
            let before = state
                .observed
                .get(key)
                .copied()
                .ok_or_else(|| NpcRuleError::MissingTrack(key.clone()))?;
            let after = state
                .tracks
                .get(key)
                .copied()
                .ok_or_else(|| NpcRuleError::MissingTrack(key.clone()))?;
            track_changes.push(NpcTrackChange {
                key: key.clone(),
                before,
                after,
            });
        }
        if effects
            .iter()
            .any(|effect| matches!(effect, NpcRuleEffect::DamagePlayer { .. }))
            && !completes
            && track_changes
                .iter()
                .all(|change| change.before == change.after)
        {
            return Err(NpcRuleError::MissingNativeResolution(
                selected_rule_keys[0].clone(),
            ));
        }
        return Ok(Some(NpcRulePlan {
            quest: program.document.quest.clone(),
            completes,
            program_digest: program.digest,
            selected_rule_keys,
            reply,
            next_topic: state.topic,
            observed_tracks: state.observed,
            track_changes,
            effects,
            inventory_before: input.inventory.clone(),
            inventory_after: state.inventory,
            inventory_failure_reply,
        }));
    }
    Ok(None)
}

pub(super) fn soul_melody_track(note: u8) -> String {
    format!("{}{note}", NPC_RULES.melody)
}

fn resolve_native<'a>(
    effect: &NpcRuleEffect,
    rule: &str,
    resolutions: &'a BTreeMap<String, Vec<NpcRuleEffect>>,
) -> Result<&'a [NpcRuleEffect], NpcRuleError> {
    let resolved = resolutions
        .get(rule)
        .ok_or_else(|| NpcRuleError::MissingNativeResolution(rule.to_owned()))?;
    let first = i64::from(NPC_RULES.first_crystal);
    // Crystal gnomeral.lua:85 and gnomelvis.lua:75-77. These are the only
    // accepted writes; the server RNG owner cannot inject a different effect.
    let valid = match effect {
        NpcRuleEffect::BigfootMatchmakerTarget => matches!(resolved.as_slice(),
            [NpcRuleEffect::Set { track, value }]
            if track == NPC_RULES.matchmaker && (first..first+i64::from(NPC_RULES.crystals)).contains(value)),
        NpcRuleEffect::BigfootSoulMelody => {
            resolved.len() == usize::from(NPC_RULES.notes)
                && (1..=NPC_RULES.notes)
                    .zip(resolved.iter())
                    .all(|(note, effect)| {
                        matches!(effect, NpcRuleEffect::Set { track, value }
                if track == &soul_melody_track(note) && (1..=NPC_RULES.tones).contains(value))
                    })
        }
        _ => false,
    };
    if !valid {
        return Err(NpcRuleError::Invalid(format!(
            "invalid native resolution: {rule}"
        )));
    }
    Ok(resolved)
}
