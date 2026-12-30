//! Completion is evaluated after independent claims, under the quest writer's locks.
//!
//! Bear Room's three reward markers are captured in
//! tools/content-schema/quest-authoring/samples/chests/claims.json (Canary
//! 04b83b51 + Crystal 9f5a72c6). The separate key-4601 claim opens access;
//! it is not a fourth treasure chest. This source slice does not certify the
//! chosen recipe's full travel or switch sequence.
//!
//! Behemoth's four required treasure claims use kv/behemothquest1..4 from
//! the same pinned capture, at (33294..33298,31658,13). The first is a
//! container reward; its existing native contents and grant owner are retained.
use super::*;
use serde::{Deserialize, Serialize};
mod written_predecessor;

facts! {
    "../../../../../content/quests/native-facts/completion-sets.json",
    CHEST_SUFFIX: text,
    CLAIM_SUFFIX: text,
    CLAIM_PREFIX: text,
    UNCLAIMED: i64,
    CLAIMED: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CompletionSet {
    /// Every group is required; one track in each group suffices.
    pub groups: Vec<Vec<String>>,
    /// These members can advance only from their own durable once-claim MINT.
    #[serde(default, skip_serializing_if = "is_false")]
    pub mint_only: bool,
    /// Optional final interaction and personal progress to settle alongside the claims.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    finish: Option<Finish>,
    /// Progress required independently of the order in which rewards were claimed;
    /// progress and once-claims may be earned independently.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    required_progress: BTreeMap<String, i64>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Finish {
    // When absent, any interaction of this quest can settle the claim set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    transition: Option<String>,
    minimum_tracks: BTreeMap<String, i64>,
}

impl QuestStateCatalogue {
    pub fn completes_after_claim_sets(
        &self,
        transition: &QuestTransition,
        stored: &BTreeMap<String, i64>,
        changes: &[QuestTrackChange],
    ) -> bool {
        self.completes_after_claim_sets_with(transition, stored, changes, &[])
    }

    /// The once-claim MINT members of `transition`'s set that leave a group
    /// unsatisfied, as (claim, claim track). The writer asks the store which of
    /// them were minted before the set existed. None once the quest is
    /// `completed`: such a claim completes it at most once.
    pub fn unsatisfied_mint_claims(
        &self,
        transition: &QuestTransition,
        stored: &BTreeMap<String, i64>,
        changes: &[QuestTrackChange],
        completed: bool,
    ) -> Vec<(&'static str, &'static str)> {
        if completed {
            return Vec::new();
        }
        let Some(rule) = self
            .completion_sets
            .get(&transition.quest)
            .filter(|rule| rule.mint_only)
        else {
            return Vec::new();
        };
        // A malformed shared document admits no historical claim.
        let Ok(members) = mint_members() else {
            return Vec::new();
        };
        let value = |key: &str| {
            changes
                .iter()
                .find(|change| change.track == key)
                .map(|change| change.after)
                .or_else(|| stored.get(key).copied())
                .unwrap_or(0)
        };
        rule.groups
            .iter()
            .filter(|group| group.iter().all(|key| value(key) < CLAIMED))
            .flatten()
            .filter_map(|key| {
                members.iter().find_map(|member| {
                    let track = &member.transition.effects.first()?.track;
                    (member.transition.quest == transition.quest && track == key)
                        .then_some((member.claim.as_str(), track.as_str()))
                })
            })
            .collect()
    }

    /// Like [`Self::completes_after_claim_sets`], with `historical` claim tracks
    /// whose once-claim was minted before its set existed, without a quest
    /// obligation. They count as claimed, and a finish bound to such a member's
    /// chest transition, which can never run again, settles on the quest's
    /// other interactions.
    pub fn completes_after_claim_sets_with(
        &self,
        transition: &QuestTransition,
        stored: &BTreeMap<String, i64>,
        changes: &[QuestTrackChange],
        historical: &[&str],
    ) -> bool {
        // A quest whose story declares its own last step completes there. Its chests stay
        // independent rewards: opening all of them neither completes nor blocks that step.
        if self
            .transitions
            .values()
            .any(|step| step.completes && step.quest == transition.quest)
        {
            return self.completes_after(transition, changes);
        }
        let historical_chest = |key: &str| {
            historical.iter().any(|track| {
                track
                    .strip_prefix(const_profile::PROGRESS_PREFIX)
                    .and_then(|marker| marker.strip_suffix(CLAIM_SUFFIX))
                    .is_some_and(|marker| key == chest_transition(marker))
            })
        };
        self.completion_sets.get(&transition.quest).map_or(
            self.completes_after(transition, changes),
            |rule| {
                let value = |key: &str| {
                    changes
                        .iter()
                        .find(|change| change.track == key)
                        .map(|change| change.after)
                        .or_else(|| stored.get(key).copied())
                        .unwrap_or(0)
                };
                rule.finish.as_ref().is_none_or(|finish| {
                    finish
                        .transition
                        .as_deref()
                        .is_none_or(|key| key == transition.key || historical_chest(key))
                        && finish
                            .minimum_tracks
                            .iter()
                            .all(|(key, minimum)| value(key) >= *minimum)
                }) && rule
                    .required_progress
                    .iter()
                    .all(|(key, minimum)| value(key) >= *minimum)
                    && rule.groups.iter().all(|group| {
                        group
                            .iter()
                            .any(|key| value(key) >= CLAIMED || historical.contains(&key.as_str()))
                    })
            },
        )
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

struct Declarations(BTreeMap<String, CompletionSet>);

impl<'de> Deserialize<'de> for Declarations {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct UniqueQuests;

        impl<'de> serde::de::Visitor<'de> for UniqueQuests {
            type Value = Declarations;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a map of unique claim-set quests")
            }

            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut map: M,
            ) -> Result<Declarations, M::Error> {
                let mut rules = BTreeMap::new();
                while let Some((quest, rule)) = map.next_entry::<String, CompletionSet>()? {
                    if rules.insert(quest, rule).is_some() {
                        return Err(serde::de::Error::custom("duplicate completion quest"));
                    }
                }
                Ok(Declarations(rules))
            }
        }

        deserializer.deserialize_map(UniqueQuests)
    }
}

fn parse_entries(
    shared: &str,
    entries: &[(&str, &str)],
) -> Result<BTreeMap<String, CompletionSet>, String> {
    let Declarations(mut rules) = serde_json::from_str(shared).map_err(|e| e.to_string())?;
    let mut files = BTreeMap::new();
    for &(name, text) in entries {
        let Declarations(entry) = serde_json::from_str(text).map_err(|e| format!("{name}: {e}"))?;
        if entry.len() != 1 {
            return Err(format!("{name}: expected one completion quest"));
        }
        for (quest, rule) in entry {
            files.insert(quest.clone(), name);
            if rules.insert(quest, rule).is_some() {
                return Err(format!("{name}: duplicate completion quest"));
            }
        }
    }
    if rules.len() > super::QUESTSTATE0_RL_05 {
        return Err("completion owner bounds".into());
    }
    let mut seen = BTreeSet::new();
    let mut claims = BTreeSet::new();
    let mut events = BTreeSet::new();
    // Shared sets come first, so a repeated member or event is refused at its entry.
    let mut ordered: Vec<_> = rules.iter().collect();
    ordered.sort_by_key(|(quest, _)| files.contains_key(*quest));
    for (quest, rule) in ordered {
        let named = |error: &str| match files.get(quest) {
            Some(name) => format!("{name}: {error}"),
            None => error.to_owned(),
        };
        if !super::valid_quest_key(quest) || rule.groups.is_empty() || rule.groups.len() > 32 {
            return Err(named("completion set bounds"));
        }
        if rule.required_progress.len() > 16
            || rule
                .required_progress
                .iter()
                .any(|(key, minimum)| !super::valid_quest_key(key) || *minimum <= 0)
        {
            return Err(named("completion progress bounds"));
        }
        if rule.finish.as_ref().is_some_and(|finish| {
            finish
                .transition
                .as_deref()
                .map_or(!rule.mint_only, |key| !super::valid_quest_key(key))
                || finish.minimum_tracks.is_empty()
                || finish.minimum_tracks.len() > 16
                || finish
                    .minimum_tracks
                    .iter()
                    .any(|(key, minimum)| !super::valid_quest_key(key) || *minimum <= 0)
        }) {
            return Err(named("completion finish bounds"));
        }
        if let Some(key) = rule
            .finish
            .as_ref()
            .and_then(|finish| finish.transition.as_ref())
            && !(rule.mint_only
                && rule
                    .groups
                    .iter()
                    .flatten()
                    .any(|marker| *key == chest_transition(marker)))
            && !events.insert(key.clone())
        {
            return Err(named("duplicate completion event"));
        }
        for group in &rule.groups {
            if group.is_empty() || group.len() > 32 {
                return Err(named("completion group bounds"));
            }
            for marker in group {
                if !super::valid_quest_key(&claim_track(marker))
                    || !seen.insert(marker.clone())
                    || !claims.insert(marker.replace('/', "."))
                    || !events.insert(chest_transition(marker))
                {
                    return Err(named("invalid or duplicate completion member"));
                }
            }
        }
    }
    Ok(rules)
}
const SHARED_CLAIM_SETS: &str = include_str!("../../../../../content/quests/claim-sets.json");

#[cfg(test)]
fn parse(text: &str) -> Result<BTreeMap<String, CompletionSet>, String> {
    parse_entries(text, &[])
}

fn declarations() -> Result<&'static BTreeMap<String, CompletionSet>, String> {
    static RULES: std::sync::OnceLock<Result<BTreeMap<String, CompletionSet>, String>> =
        std::sync::OnceLock::new();
    RULES
        .get_or_init(|| parse_entries(SHARED_CLAIM_SETS, crate::r4_entries::R4_CLAIM_SETS))
        .as_ref()
        .map_err(Clone::clone)
}
fn chest_transition(marker: &str) -> String {
    format!("{TRANSITION_PREFIX}{marker}{CHEST_SUFFIX}")
}

fn claim_track(marker: &str) -> String {
    format!("{}{marker}{CLAIM_SUFFIX}", const_profile::PROGRESS_PREFIX)
}

fn member_transition(
    quest: &str,
    marker: &str,
    rule: &CompletionSet,
) -> Result<QuestTransition, String> {
    let effect = if rule.mint_only {
        QuestEffectKind::SetWithBinding {
            value: CLAIMED,
            binding: Sha256::new()
                .chain_update(b"oteryn:mint-completion-member/v1")
                .chain_update(
                    serde_json::to_vec(&(quest, marker, rule)).map_err(|e| e.to_string())?,
                )
                .finalize()
                .into(),
        }
    } else {
        QuestEffectKind::Set(CLAIMED)
    };
    Ok(QuestTransition {
        key: chest_transition(marker),
        quest: quest.into(),
        effects: vec![QuestEffect {
            track: claim_track(marker),
            from: QuestComparison::Eq(UNCLAIMED),
            effect,
        }],
        completes: false,
        experience: None,
        world_change: None,
    })
}
struct MintMember {
    claim: String,
    transition: QuestTransition,
}
fn mint_members() -> Result<&'static [MintMember], String> {
    static MEMBERS: std::sync::OnceLock<Result<Vec<MintMember>, String>> =
        std::sync::OnceLock::new();
    MEMBERS
        .get_or_init(|| {
            let mut members = Vec::new();
            for (quest, rule) in declarations()? {
                if rule.mint_only {
                    for marker in rule.groups.iter().flatten() {
                        members.push(MintMember {
                            claim: format!("{CLAIM_PREFIX}{}", marker.replace('/', ".")),
                            transition: member_transition(quest, marker, rule)?,
                        });
                    }
                }
            }
            Ok(members)
        })
        .as_ref()
        .map(Vec::as_slice)
        .map_err(Clone::clone)
}
pub fn mint_transitions() -> Result<Vec<QuestTransition>, String> {
    Ok(mint_members()?
        .iter()
        .map(|m| m.transition.clone())
        .collect())
}
/// Only the shared canonical claim binder selects this immutable obligation.
pub fn mint_transition_for_claim(claim: &str) -> Result<Option<&'static str>, String> {
    Ok(mint_members()?
        .iter()
        .find(|m| m.claim == claim)
        .map(|m| m.transition.key.as_str()))
}
/// The durable writer requires the matching MINT receipt, including on cold recovery.
pub fn required_mint_claim(transition: &str) -> Result<Option<&'static str>, String> {
    Ok(mint_members()?
        .iter()
        .find(|m| m.transition.key == transition)
        .map(|m| m.claim.as_str()))
}

fn omitted_authored_progress(
    base: &QuestStateCatalogue,
    quest: &str,
    key: &str,
    minimum: i64,
) -> Result<bool, String> {
    if base
        .authored_bindings()
        .is_some_and(|bindings| bindings.quests.iter().any(|binding| binding.quest == quest))
    {
        return Ok(false);
    }
    static REGISTERED: std::sync::OnceLock<
        Result<Option<super::authored_bindings::Bindings>, String>,
    > = std::sync::OnceLock::new();
    let registered = REGISTERED
        .get_or_init(super::authored_bindings::embedded::load)
        .as_ref()
        .map_err(Clone::clone)?;
    Ok(registered.as_ref().is_some_and(|bindings| {
        bindings.quests.iter().any(|binding| {
            binding.quest == quest
                && binding.tracks.iter().any(|track| {
                    track.key == key && (track.minimum..=track.maximum).contains(&minimum)
                })
        })
    }))
}

pub fn extend(base: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    let declarations = declarations()?;
    let mut tracks: Vec<_> = base.tracks.values().cloned().collect();
    let mut transitions: Vec<_> = base.transitions.values().cloned().collect();
    let mut rules = BTreeMap::new();
    for (quest, declaration) in declarations {
        if declaration.groups.is_empty() || declaration.groups.len() > 32 {
            return Err("completion set bounds".into());
        }
        if let Some(finish) = &declaration.finish {
            let has_binding = base.authored_bindings().is_some_and(|bindings| {
                bindings
                    .quests
                    .iter()
                    .any(|binding| binding.quest == *quest)
            });
            let owns_finish = finish.transition.as_deref().is_none_or(|key| {
                base.transition(key)
                    .is_some_and(|transition| transition.quest == *quest)
                    || (declaration.mint_only
                        && declaration
                            .groups
                            .iter()
                            .flatten()
                            .any(|marker| key == chest_transition(marker)))
            });
            if !owns_finish
                || finish.minimum_tracks.iter().any(|(key, minimum)| {
                    base.track(key).map_or_else(
                        || has_binding,
                        |track| track.quest != *quest || !(track.min..=track.max).contains(minimum),
                    )
                })
            {
                return Err(
                    "completion finish requires its exact quest tracks and transition".into(),
                );
            }
        }
        for (key, minimum) in &declaration.required_progress {
            let valid = if let Some(track) = base.track(key) {
                track.quest == *quest && (track.min..=track.max).contains(minimum)
            } else {
                // An explicit snapshot that omits a canonical kill track cannot earn it.
                omitted_authored_progress(&base, quest, key, *minimum)?
            };
            if !valid {
                return Err("completion requires its exact quest progress tracks".into());
            }
        }
        let mut seen = BTreeSet::new();
        let mut groups = Vec::new();
        for group in &declaration.groups {
            if group.is_empty() || group.len() > 32 {
                return Err("completion group bounds".into());
            }
            let mut keys = Vec::new();
            for marker in group {
                if !seen.insert(marker.clone()) {
                    return Err("duplicate completion claim".into());
                }
                let key = claim_track(marker);
                tracks.push(QuestTrack {
                    key: key.clone(),
                    quest: quest.clone(),
                    initial: UNCLAIMED,
                    min: UNCLAIMED,
                    max: CLAIMED,
                });
                transitions.push(member_transition(quest, marker, declaration)?);
                keys.push(key);
            }
            groups.push(keys);
        }
        rules.insert(
            quest.clone(),
            CompletionSet {
                groups,
                mint_only: declaration.mint_only,
                finish: declaration.finish.clone(),
                required_progress: declaration.required_progress.clone(),
            },
        );
    }
    let mut catalogue =
        QuestStateCatalogue::new(base.content_revision.clone(), tracks, transitions)
            .map_err(|e| format!("{e:?}"))?;
    for (quest, hash) in &base.hashes {
        if !rules.contains_key(quest) {
            catalogue.hashes.insert(quest.clone(), *hash);
        }
    }
    for (quest, rule) in &rules {
        let hash = catalogue.hashes.get_mut(quest).ok_or("completion owner")?;
        *hash = Sha256::new()
            .chain_update(*hash)
            .chain_update(serde_json::to_vec(rule).map_err(|e| e.to_string())?)
            .finalize()
            .into();
    }
    catalogue.npc_legacy = base.npc_legacy;
    catalogue.predecessors = base.predecessors;
    catalogue.authored_bindings = base.authored_bindings;
    catalogue.native_recipe_evidence = base.native_recipe_evidence;
    retain_alawar_predecessor(&mut catalogue, &rules)?;
    retain_draconia_predecessor(&mut catalogue, &rules)?;
    retain_classic_predecessors(&mut catalogue, &rules)?;
    written_predecessor::retain(&mut catalogue, &rules)?;
    catalogue.completion_sets = rules;
    Ok(catalogue)
}

// These snapshots select how to reconstruct old saves. They are deliberately
// separate from CompletionSet, whose serialized bytes enter the published hash.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Predecessors<'a> {
    draconia: &'a str,
    doors: [(u16, u16); 2],
    depth: u8,
    previous_depth: u8,
    ordinal: u8,
    key_number: u16,
    alawar: &'a str,
    #[serde(borrow)]
    transitions: [&'a str; 3],
    koshei: &'a str,
    paradox: &'a str,
    reward_prefix: &'a str,
    story_tracks: usize,
}

fn predecessors() -> Result<Predecessors<'static>, String> {
    let prior: Predecessors = serde_json::from_str(include_str!(
        "../../../../../content/quests/claim-set-predecessors.json"
    ))
    .map_err(|e| e.to_string())?;
    let mut seen = BTreeSet::new();
    if prior.doors[0] == prior.doors[1]
        || prior.story_tracks == 0
        || prior.reward_prefix.is_empty()
        || [prior.draconia, prior.alawar, prior.koshei, prior.paradox]
            .into_iter()
            .chain(prior.transitions)
            .any(|key| !super::valid_quest_key(key) || !seen.insert(key))
    {
        return Err("invalid or duplicate claim-set predecessor".into());
    }
    Ok(prior)
}

// The two corrected door placements changed their transition binding digests.
// Reconstruct the saved completion-set hash using the old depth byte.
fn retain_draconia_predecessor(
    catalogue: &mut QuestStateCatalogue,
    rules: &BTreeMap<String, CompletionSet>,
) -> Result<(), String> {
    let prior = predecessors()?;
    let quest = prior.draconia;
    let Some(binding) = catalogue.authored_bindings().and_then(|bindings| {
        bindings
            .quests
            .iter()
            .find(|binding| binding.quest == quest)
    }) else {
        return Ok(());
    };
    let mut transitions: BTreeMap<_, _> = catalogue
        .transitions
        .iter()
        .filter(|(_, transition)| transition.quest == quest)
        .map(|(key, transition)| (key.clone(), transition.clone()))
        .collect();
    for (x, y) in prior.doors {
        let (x, y) = (u64::from(x), u64::from(y));
        let placement =
            (x << 32) | (y << 16) | (u64::from(prior.depth) << 8) | u64::from(prior.ordinal);
        let Some((door, completes)) =
            binding
                .stages
                .iter()
                .find_map(|stage| match &stage.trigger {
                    authored_bindings::Trigger::DoorUse { usage }
                        if usage.native_placement_key == placement
                            && usage.key_number == prior.key_number =>
                    {
                        Some((usage, stage.completes))
                    }
                    _ => None,
                })
        else {
            return Ok(());
        };
        let mut previous = door.clone();
        previous.native_placement_key = (x << 32)
            | (y << 16)
            | (u64::from(prior.previous_depth) << 8)
            | u64::from(prior.ordinal);
        transitions.insert(previous.key.clone(), previous.transition(quest, completes)?);
    }
    let rule = rules.get(quest).ok_or("Draconia completion rule")?;
    let hash = Sha256::new()
        .chain_update(super::definition_hash(
            quest,
            &catalogue.tracks,
            &transitions,
        ))
        .chain_update(serde_json::to_vec(rule).map_err(|error| error.to_string())?)
        .finalize()
        .into();
    catalogue
        .predecessors
        .entry(quest.into())
        .or_default()
        .push(NpcDefinitionPredecessor {
            hash,
            defaults: BTreeMap::new(),
        });
    Ok(())
}

// Preserve receipts from the source approaches and the previous Crown claim set.
fn retain_classic_predecessors(
    catalogue: &mut QuestStateCatalogue,
    rules: &BTreeMap<String, CompletionSet>,
) -> Result<(), String> {
    for (file, quest, before) in super::definition_predecessors::before_death_objectives()? {
        let objective = super::death_objectives::load()?
            .iter()
            .find(|row| row.key == before.objective)
            .ok_or_else(|| format!("{file}: unknown death objective {}", before.objective))?;
        let plan = super::death_objectives::plan_key(objective)?;
        let tracks: BTreeMap<_, _> = catalogue
            .tracks
            .iter()
            .filter(|(key, track)| track.quest == quest && !before.tracks.contains(*key))
            .map(|(key, track)| (key.clone(), track.clone()))
            .collect();
        let transitions: BTreeMap<_, _> = catalogue
            .transitions
            .iter()
            .filter(|(key, transition)| {
                transition.quest == quest
                    && key.as_str() != objective.key
                    && key.as_str() != plan
                    && !before.transitions.contains(*key)
                    && !transition
                        .effects
                        .iter()
                        .any(|effect| before.tracks.contains(&effect.track))
            })
            .map(|(key, transition)| (key.clone(), transition.clone()))
            .collect();
        let mut hash = super::definition_hash(quest, &tracks, &transitions);
        if before.had_claim_set {
            let mut rule = rules.get(quest).cloned().ok_or("classic claim set")?;
            rule.required_progress
                .retain(|track, _| !before.tracks.contains(track));
            hash = Sha256::new()
                .chain_update(hash)
                .chain_update(serde_json::to_vec(&rule).map_err(|error| error.to_string())?)
                .finalize()
                .into();
        }
        catalogue
            .predecessors
            .entry(quest.into())
            .or_default()
            .push(super::NpcDefinitionPredecessor {
                hash: super::published_quest_pins::published_hash(quest, hash),
                defaults: tracks
                    .into_iter()
                    .map(|(key, track)| (key, track.initial))
                    .collect(),
            });
    }
    Ok(())
}

// The original approach and the two independent chest transitions have the same
// track defaults. A saved partial quest may finish the new route with those claims.
fn retain_alawar_predecessor(
    catalogue: &mut QuestStateCatalogue,
    rules: &BTreeMap<String, CompletionSet>,
) -> Result<(), String> {
    let prior = predecessors()?;
    let quest = prior.alawar;
    let Some(rule) = rules.get(quest).filter(|rule| rule.finish.is_some()) else {
        return Ok(());
    };
    let mut transitions = BTreeMap::new();
    let mut tracks = BTreeMap::new();
    for key in prior.transitions {
        let transition = catalogue
            .transition(key)
            .filter(|t| t.quest == quest)
            .ok_or("Alawar predecessor transition")?;
        for effect in &transition.effects {
            let track = catalogue
                .track(&effect.track)
                .filter(|t| t.quest == quest)
                .ok_or("Alawar predecessor track")?;
            tracks.insert(track.key.clone(), track.clone());
        }
        transitions.insert(key.to_owned(), transition.clone());
    }
    let original_rule = CompletionSet {
        finish: None,
        ..rule.clone()
    };
    let hash = Sha256::new()
        .chain_update(super::definition_hash(quest, &tracks, &transitions))
        .chain_update(serde_json::to_vec(&original_rule).map_err(|error| error.to_string())?)
        .finalize()
        .into();
    catalogue
        .predecessors
        .entry(quest.into())
        .or_default()
        .push(super::NpcDefinitionPredecessor {
            hash,
            defaults: BTreeMap::new(),
        });
    Ok(())
}

pub(super) fn journey_predecessors(
    catalogue: &QuestStateCatalogue,
    bindings: &super::authored_bindings::Bindings,
) -> Result<BTreeMap<String, super::NpcDefinitionPredecessor>, String> {
    let prior = predecessors()?;
    let mut predecessors = BTreeMap::new();
    for quest in [prior.koshei, prior.paradox] {
        if !bindings.quests.iter().any(|binding| binding.quest == quest) {
            continue;
        }
        let mut tracks: BTreeMap<_, _> = catalogue
            .tracks
            .iter()
            .filter(|(_, track)| track.quest == quest)
            .map(|(key, track)| (key.clone(), track.clone()))
            .collect();
        let mut transitions: BTreeMap<_, _> = catalogue
            .transitions
            .iter()
            .filter(|(_, transition)| transition.quest == quest)
            .map(|(key, transition)| (key.clone(), transition.clone()))
            .collect();
        let hash = if quest == prior.koshei {
            // Before the tomb journey, the two independent chest tracks already
            // belonged to the published definition.
            let declaration = declarations()?.get(quest).ok_or("Koshei completion rule")?;
            let mut rule = declaration.clone();
            for marker in rule.groups.iter_mut().flatten() {
                let transition = member_transition(quest, marker, declaration)?;
                let key = transition.effects[0].track.clone();
                tracks.insert(
                    key.clone(),
                    QuestTrack {
                        key: key.clone(),
                        quest: quest.into(),
                        initial: UNCLAIMED,
                        min: UNCLAIMED,
                        max: CLAIMED,
                    },
                );
                transitions.insert(transition.key.clone(), transition);
                *marker = key;
            }
            Sha256::new()
                .chain_update(super::definition_hash(quest, &tracks, &transitions))
                .chain_update(serde_json::to_vec(&rule).map_err(|error| error.to_string())?)
                .finalize()
                .into()
        } else {
            // The published dialogue only wrote the story track. Reconstruct
            // the exact prior transition, including its admission binding.
            for mut callback in super::reward_callbacks::load()?
                .into_iter()
                .filter(|callback| {
                    callback.quest == quest && callback.key.starts_with(prior.reward_prefix)
                })
            {
                callback.storage.truncate(prior.story_tracks);
                let transition = super::reward_callbacks::primary_transition(&callback)?;
                transitions.insert(transition.key.clone(), transition);
            }
            super::definition_hash(quest, &tracks, &transitions)
        };
        predecessors.insert(
            quest.into(),
            super::NpcDefinitionPredecessor {
                hash,
                defaults: BTreeMap::new(),
            },
        );
    }
    // The published definition already records the entry that the binding extends.
    for quest in super::definition_predecessors::extended_without_defaults()? {
        if bindings.quests.iter().any(|binding| binding.quest == quest)
            && let Some(hash) = catalogue.definition_hash(quest)
        {
            predecessors.insert(
                quest.into(),
                super::NpcDefinitionPredecessor {
                    hash,
                    defaults: BTreeMap::new(),
                },
            );
        }
    }
    Ok(predecessors)
}

impl QuestStateCatalogue {
    /// Claim markers for journeys added after their chests were already live.
    pub fn historical_mint_tracks(&self, quest: &str) -> impl Iterator<Item = (&str, String)> {
        self.completion_sets
            .get(quest)
            .filter(|rule| rule.mint_only && !rule.required_progress.is_empty())
            .into_iter()
            .flat_map(|rule| &rule.groups)
            .flatten()
            .filter_map(|track| {
                let source = track
                    .strip_prefix(const_profile::PROGRESS_PREFIX)?
                    .strip_suffix(CLAIM_SUFFIX)?;
                Some((
                    track.as_str(),
                    format!("{CLAIM_PREFIX}{}", source.replace('/', ".")),
                ))
            })
    }

    pub fn completion_tracks(&self, quest: &str) -> impl Iterator<Item = &str> {
        self.completion_sets
            .get(quest)
            .into_iter()
            .flat_map(|rule| {
                rule.groups
                    .iter()
                    .flatten()
                    .chain(rule.required_progress.keys())
                    .chain(
                        rule.finish
                            .iter()
                            .flat_map(|finish| finish.minimum_tracks.keys()),
                    )
                    .map(String::as_str)
            })
    }
}

#[cfg(test)]
#[path = "r4a5_claim_sets.rs"]
mod r4a5_claim_sets;

#[cfg(test)]
mod declared_last_step_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod journey_predecessor_tests;

#[cfg(test)]
mod mint_authority_tests;
