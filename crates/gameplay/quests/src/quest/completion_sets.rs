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
            .filter(|group| group.iter().all(|key| value(key) < 1))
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
                    .strip_prefix("oteryn:quest-progress/")
                    .and_then(|marker| marker.strip_suffix("/claimed"))
                    .is_some_and(|marker| key == format!("oteryn:quest-transition/{marker}/chest"))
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
                            .any(|key| value(key) >= 1 || historical.contains(&key.as_str()))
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
                    .any(|marker| *key == format!("oteryn:quest-transition/{marker}/chest")))
            && !events.insert(key.clone())
        {
            return Err(named("duplicate completion event"));
        }
        for group in &rule.groups {
            if group.is_empty() || group.len() > 32 {
                return Err(named("completion group bounds"));
            }
            for marker in group {
                if !super::valid_quest_key(&format!("oteryn:quest-progress/{marker}/claimed"))
                    || !seen.insert(marker.clone())
                    || !claims.insert(marker.replace('/', "."))
                    || !events.insert(format!("oteryn:quest-transition/{marker}/chest"))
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
fn member_transition(
    quest: &str,
    marker: &str,
    rule: &CompletionSet,
) -> Result<QuestTransition, String> {
    let effect = if rule.mint_only {
        QuestEffectKind::SetWithBinding {
            value: 1,
            binding: Sha256::new()
                .chain_update(b"oteryn:mint-completion-member/v1")
                .chain_update(
                    serde_json::to_vec(&(quest, marker, rule)).map_err(|e| e.to_string())?,
                )
                .finalize()
                .into(),
        }
    } else {
        QuestEffectKind::Set(1)
    };
    Ok(QuestTransition {
        key: format!("oteryn:quest-transition/{marker}/chest"),
        quest: quest.into(),
        effects: vec![QuestEffect {
            track: format!("oteryn:quest-progress/{marker}/claimed"),
            from: QuestComparison::Eq(0),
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
                            claim: format!("oteryn:reward-claim.{}", marker.replace('/', ".")),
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
            let owns_finish =
                finish.transition.as_deref().is_none_or(|key| {
                    base.transition(key)
                        .is_some_and(|transition| transition.quest == *quest)
                        || (declaration.mint_only
                            && declaration.groups.iter().flatten().any(|marker| {
                                key == format!("oteryn:quest-transition/{marker}/chest")
                            }))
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
                let key = format!("oteryn:quest-progress/{marker}/claimed");
                tracks.push(QuestTrack {
                    key: key.clone(),
                    quest: quest.clone(),
                    initial: 0,
                    min: 0,
                    max: 1,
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
    catalogue.completion_sets = rules;
    Ok(catalogue)
}

// The two corrected door placements changed their transition binding digests.
// Reconstruct the saved completion-set hash using the old depth byte.
fn retain_draconia_predecessor(
    catalogue: &mut QuestStateCatalogue,
    rules: &BTreeMap<String, CompletionSet>,
) -> Result<(), String> {
    const QUEST: &str = "oteryn:quest.draconia_quest";
    let Some(binding) = catalogue.authored_bindings().and_then(|bindings| {
        bindings
            .quests
            .iter()
            .find(|binding| binding.quest == QUEST)
    }) else {
        return Ok(());
    };
    let mut transitions: BTreeMap<_, _> = catalogue
        .transitions
        .iter()
        .filter(|(_, transition)| transition.quest == QUEST)
        .map(|(key, transition)| (key.clone(), transition.clone()))
        .collect();
    for (x, y) in [(32675_u64, 31649_u64), (32676, 31671)] {
        let placement = (x << 32) | (y << 16) | (10 << 8) | 1;
        let Some((door, completes)) =
            binding
                .stages
                .iter()
                .find_map(|stage| match &stage.trigger {
                    authored_bindings::Trigger::DoorUse { usage }
                        if usage.native_placement_key == placement && usage.key_number == 3012 =>
                    {
                        Some((usage, stage.completes))
                    }
                    _ => None,
                })
        else {
            return Ok(());
        };
        let mut previous = door.clone();
        previous.native_placement_key = (x << 32) | (y << 16) | (246 << 8) | 1;
        transitions.insert(previous.key.clone(), previous.transition(QUEST, completes)?);
    }
    let rule = rules.get(QUEST).ok_or("Draconia completion rule")?;
    let hash = Sha256::new()
        .chain_update(super::definition_hash(
            QUEST,
            &catalogue.tracks,
            &transitions,
        ))
        .chain_update(serde_json::to_vec(rule).map_err(|error| error.to_string())?)
        .finalize()
        .into();
    catalogue
        .predecessors
        .entry(QUEST.into())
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
    const QUEST: &str = "oteryn:quest.alawar_s_vault_quest";
    let Some(rule) = rules.get(QUEST).filter(|rule| rule.finish.is_some()) else {
        return Ok(());
    };
    let mut transitions = BTreeMap::new();
    let mut tracks = BTreeMap::new();
    for key in [
        "oteryn:quest-callback/m01b/alawar-s-vault/s1/entry",
        "oteryn:quest-transition/kv/alawars_vault1/chest",
        "oteryn:quest-transition/kv/alawars_vault2/chest",
    ] {
        let transition = catalogue
            .transition(key)
            .filter(|t| t.quest == QUEST)
            .ok_or("Alawar predecessor transition")?;
        for effect in &transition.effects {
            let track = catalogue
                .track(&effect.track)
                .filter(|t| t.quest == QUEST)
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
        .chain_update(super::definition_hash(QUEST, &tracks, &transitions))
        .chain_update(serde_json::to_vec(&original_rule).map_err(|error| error.to_string())?)
        .finalize()
        .into();
    catalogue
        .predecessors
        .entry(QUEST.into())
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
    const KOSHEI: &str = "oteryn:quest.koshei_the_deathless_quest";
    const PARADOX: &str = "oteryn:quest.the_paradox_tower_quest";
    let mut predecessors = BTreeMap::new();
    for quest in [KOSHEI, PARADOX] {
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
        let hash = if quest == KOSHEI {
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
                        initial: 0,
                        min: 0,
                        max: 1,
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
                    callback.quest == quest
                        && callback.key.starts_with("oteryn:quest-reward/l6-paradox-")
                })
            {
                callback.storage.truncate(1);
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
                    .strip_prefix("oteryn:quest-progress/")?
                    .strip_suffix("/claimed")?;
                Some((
                    track.as_str(),
                    format!("oteryn:reward-claim.{}", source.replace('/', ".")),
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
mod tests {
    use super::*;
    #[test]
    fn alternative_claim_group_accepts_either_member() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let mut catalogue = lowered.catalogue().clone();
        let quest = "oteryn:quest.bear_room_quest";
        let keys: Vec<_> = catalogue
            .completion_tracks(quest)
            .map(str::to_owned)
            .collect();
        catalogue.completion_sets.insert(
            quest.into(),
            CompletionSet {
                mint_only: false,
                finish: None,
                required_progress: BTreeMap::new(),
                groups: vec![
                    vec![keys[0].clone(), keys[1].clone()],
                    vec![keys[2].clone()],
                ],
            },
        );
        let transition = catalogue
            .transition("oteryn:quest-transition/kv/bear_chest3/chest")
            .ok_or("claim")?;
        for alternative in &keys[..2] {
            let stored = BTreeMap::from([(alternative.clone(), 1)]);
            let changes = catalogue
                .evaluate(transition, &stored, 0)
                .map_err(|e| format!("{e:?}"))?;
            assert!(catalogue.completes_after_claim_sets(transition, &stored, &changes));
        }
        assert!(!catalogue.completes_after_claim_sets(transition, &BTreeMap::new(), &[]));
        Ok(())
    }

    #[test]
    fn black_knight_requires_personal_kill_even_after_both_claims() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let catalogue = lowered.catalogue();
        let death = catalogue
            .transition("oteryn:quest-death/black-knight")
            .ok_or("Black Knight death transition")?;
        let mut stored = BTreeMap::from([
            ("oteryn:quest-progress/kv/blackknight1/claimed".into(), 1),
            ("oteryn:quest-progress/kv/blackknight2/claimed".into(), 1),
            ("oteryn:quest-progress/black-knight/chamber".into(), 1),
        ]);
        let chest = catalogue
            .transition("oteryn:quest-transition/kv/blackknight2/chest")
            .ok_or("Black Knight chest transition")?;
        assert!(!catalogue.completes_after_claim_sets(chest, &stored, &[]));
        let changes = catalogue
            .evaluate(death, &stored, 0)
            .map_err(|e| format!("{e:?}"))?;
        assert!(catalogue.completes_after_claim_sets(death, &stored, &changes));
        stored.remove("oteryn:quest-progress/kv/blackknight1/claimed");
        assert!(!catalogue.completes_after_claim_sets(death, &stored, &changes));
        Ok(())
    }

    // A once-claim minted before its set existed carries no obligation, so its
    // claim track stays 0 and the chest refuses a second USE.
    #[test]
    fn claims_minted_before_their_set_still_complete_it() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let catalogue = lowered.catalogue();
        let other_interaction = |quest: &str| {
            catalogue
                .transitions
                .values()
                .find(|t| t.quest == quest && !t.key.ends_with("/chest"))
                .ok_or(format!("{quest} interaction"))
        };

        // Strong Potions finishes only on the bag's chest transition.
        let quest = "oteryn:quest.strong_potions_quest";
        let bag = "oteryn:quest-progress/quest/u8_1/strong_potions/reward/claimed";
        let discovered = BTreeMap::from([(
            "oteryn:quest-progress/authored/strong-potions/stage".to_owned(),
            2,
        )]);
        let interaction = other_interaction(quest)?;
        assert!(!catalogue.completes_after_claim_sets(interaction, &discovered, &[]));
        assert_eq!(
            catalogue.unsatisfied_mint_claims(interaction, &discovered, &[], false),
            [("oteryn:reward-claim.quest.u8_1.strong_potions.reward", bag)]
        );
        // Once completed, a re-step of the discovery tile (stage 2) asks for no
        // historical claim, so it never completes the quest again.
        assert!(
            catalogue
                .unsatisfied_mint_claims(interaction, &discovered, &[], true)
                .is_empty()
        );
        assert!(catalogue.completes_after_claim_sets_with(interaction, &discovered, &[], &[bag]));
        assert!(!catalogue.completes_after_claim_sets_with(
            interaction,
            &BTreeMap::new(),
            &[],
            &[bag]
        ));

        // Steel Helmet: one historical chest still needs the other three.
        let quest = "oteryn:quest.steel_helmet_quest";
        let chest = |n: u8| format!("oteryn:quest-progress/kv/steelhelmet{n}/claimed");
        let fourth = chest(4);
        let mut stored = BTreeMap::from([(
            "oteryn:quest-progress/authored/steel-helmet/stage".to_owned(),
            2,
        )]);
        for n in 1..=3 {
            stored.insert(chest(n), 1);
        }
        let interaction = other_interaction(quest)?;
        assert!(!catalogue.completes_after_claim_sets(interaction, &stored, &[]));
        assert_eq!(
            catalogue.unsatisfied_mint_claims(interaction, &stored, &[], false),
            [("oteryn:reward-claim.kv.steelhelmet4", fourth.as_str())]
        );
        assert!(
            catalogue
                .unsatisfied_mint_claims(interaction, &stored, &[], true)
                .is_empty()
        );
        assert!(catalogue.completes_after_claim_sets_with(interaction, &stored, &[], &[&fourth]));
        stored.remove(&chest(3));
        assert!(!catalogue.completes_after_claim_sets_with(interaction, &stored, &[], &[&fourth]));

        // Berserker Treasure: the historical pearls still need six kills.
        let death = catalogue
            .transition("oteryn:quest-death/berserker-treasure")
            .ok_or("Berserker death transition")?;
        let pearls =
            "oteryn:quest-progress/quest/u6_4/berserker_treasure/rewards/white_pearls/claimed";
        let kills = "oteryn:quest-progress/berserker-treasure/kills";
        for (count, completes) in [(6, true), (5, false)] {
            let stored = BTreeMap::from([(kills.to_owned(), count)]);
            assert!(!catalogue.completes_after_claim_sets(death, &stored, &[]));
            assert_eq!(
                catalogue.completes_after_claim_sets_with(death, &stored, &[], &[pearls]),
                completes,
                "{count} kills"
            );
        }
        // A claimed track leaves nothing for the store to prove.
        let claimed = BTreeMap::from([(pearls.to_owned(), 1)]);
        assert!(
            catalogue
                .unsatisfied_mint_claims(death, &claimed, &[], false)
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn minotaur_leather_requires_its_mint_receipt() -> Result<(), String> {
        let claim = "oteryn:reward-claim.kv.minotaurleatherquest";
        let transition = "oteryn:quest-transition/kv/minotaurleatherquest/chest";
        assert_eq!(mint_transition_for_claim(claim)?, Some(transition));
        assert_eq!(required_mint_claim(transition)?, Some(claim));
        Ok(())
    }

    /// The only claim-set quest whose authored story declares its own last step.
    const STORY_COMPLETED: &str = "oteryn:quest.dreamer_s_challenge_quest";

    #[test]
    fn declared_last_step_completes_with_or_without_the_chests() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let catalogue = lowered.catalogue();
        let declared: Vec<_> = catalogue
            .transitions
            .values()
            .filter(|step| step.completes && catalogue.completion_sets.contains_key(&step.quest))
            .map(|step| (step.quest.as_str(), step.key.as_str()))
            .collect();
        assert_eq!(
            declared,
            [(
                STORY_COMPLETED,
                "oteryn:quest-reward/dreamers-challenge/report"
            )]
        );
        let report = catalogue.transition(declared[0].1).ok_or("report")?;
        let chest = catalogue
            .transition("oteryn:quest-transition/quest/u7_9/dreamers_challenge/chests_wine/chest")
            .ok_or("chest")?;
        let chests: BTreeMap<String, i64> = catalogue
            .completion_tracks(STORY_COMPLETED)
            .map(|track| (track.to_owned(), 1))
            .collect();
        assert_eq!(chests.len(), 4);
        for stored in [&BTreeMap::new(), &chests] {
            assert!(catalogue.completes_after_claim_sets(report, stored, &[]));
            assert!(!catalogue.completes_after_claim_sets(chest, stored, &[]));
        }
        Ok(())
    }

    #[test]
    fn every_declared_set_requires_all_groups_in_any_order() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let catalogue = lowered.catalogue();
        // Devil Helmet and Dragon Corpse add two source claim sets; the q115 train 2
        // Panpipe quest adds its one-group `kv/panpipe` set; Minotaur Leather adds
        // its mint-only `kv/minotaurleatherquest` set.
        let shared = parse(SHARED_CLAIM_SETS)?;
        assert_eq!(shared.len(), 38);
        assert_eq!(catalogue.completion_sets.len(), declarations()?.len());
        for quest in shared.keys() {
            // `declared_last_step_completes_with_or_without_the_chests` covers this quest.
            if quest == STORY_COMPLETED {
                continue;
            }
            let rule = &catalogue.completion_sets[quest];
            if quest == "oteryn:quest.fanfare_quest" {
                // Crystal chest.lua:1680-1687: the access key is not final loot.
                assert_eq!(
                    rule.groups,
                    vec![vec!["oteryn:quest-progress/kv/fanfare/claimed".to_owned()]]
                );
            } else if quest == "oteryn:quest.sanctuary_of_the_lizard_god" {
                // TibiaWiki: the Legion Helmet chest is the quest's only reward.
                assert_eq!(
                    rule.groups,
                    vec![vec![
                        "oteryn:quest-progress/kv/legiondawnport/claimed".to_owned()
                    ]]
                );
            } else if quest == "oteryn:quest.dragon_corpse_quest" {
                assert!(rule.mint_only);
                assert_eq!(
                    rule.groups,
                    vec![vec![
                        "oteryn:quest-progress/kv/dragoncorpse/claimed".to_owned()
                    ]]
                );
            } else if quest == "oteryn:quest.strong_potions_quest" {
                assert!(rule.mint_only);
                assert_eq!(
                    rule.groups,
                    vec![vec![
                        "oteryn:quest-progress/quest/u8_1/strong_potions/reward/claimed".to_owned()
                    ]]
                );
            } else if quest == "oteryn:quest.panpipe_quest" {
                // q115 train 2: the lake panpipes are the quest's only once-claim.
                assert!(rule.mint_only);
                assert_eq!(
                    rule.groups,
                    vec![vec!["oteryn:quest-progress/kv/panpipe/claimed".to_owned()]]
                );
            } else if quest == "oteryn:quest.minotaur_leather_quest" {
                // The Minotaur Leather chest is the quest's only once-claim.
                assert!(rule.mint_only);
                assert_eq!(
                    rule.groups,
                    vec![vec![
                        "oteryn:quest-progress/kv/minotaurleatherquest/claimed".to_owned()
                    ]]
                );
            } else if quest == "oteryn:quest.berserker_treasure_quest" {
                assert!(rule.mint_only);
                assert_eq!(
                    rule.groups,
                    vec![vec!["oteryn:quest-progress/quest/u6_4/berserker_treasure/rewards/white_pearls/claimed".to_owned()]]
                );
                let death = catalogue
                    .transition("oteryn:quest-death/berserker-treasure")
                    .ok_or("death")?;
                let mut stored = BTreeMap::from([(rule.groups[0][0].clone(), 1)]);
                assert!(!catalogue.completes_after_claim_sets(death, &stored, &[]));
                stored.extend(rule.required_progress.clone());
                assert!(catalogue.completes_after_claim_sets(death, &stored, &[]));
            } else if !rule.required_progress.is_empty()
                && quest != "oteryn:quest.black_knight_quest"
            {
                assert!(rule.mint_only, "{quest}: native mint owns the claim");
                let groups = if quest == "oteryn:quest.wedding_ring_quest" {
                    2
                } else {
                    1
                };
                assert_eq!(rule.groups.len(), groups);
            } else {
                assert!(
                    rule.groups.len() >= 2,
                    "{quest}: independent treasure claims"
                );
            }
            // Exercise every group as the first and the last claim. Each group is
            // independently necessary.
            for shift in 0..rule.groups.len() {
                for reverse in [false, true] {
                    let mut stored = rule.required_progress.clone();
                    let mut last_claim = None;
                    for index in 0..rule.groups.len() {
                        let position = if reverse {
                            (shift + rule.groups.len() - index) % rule.groups.len()
                        } else {
                            (shift + index) % rule.groups.len()
                        };
                        let track = &rule.groups[position][0];
                        let marker = track
                            .strip_prefix("oteryn:quest-progress/")
                            .and_then(|key| key.strip_suffix("/claimed"))
                            .ok_or("claim track")?;
                        let key = format!("oteryn:quest-transition/{marker}/chest");
                        let transition = catalogue.transition(&key).ok_or("claim transition")?;
                        last_claim = Some(transition);
                        assert_eq!(&transition.quest, quest);
                        let changes = catalogue
                            .evaluate(transition, &stored, 0)
                            .map_err(|e| format!("{e:?}"))?;
                        assert_eq!(
                            catalogue.completes_after_claim_sets(transition, &stored, &changes),
                            rule.finish.is_none() && index + 1 == rule.groups.len(),
                            "{quest}: {key}"
                        );
                        for progress in rule.required_progress.keys() {
                            let mut missing = stored.clone();
                            missing.remove(progress);
                            assert!(
                                !catalogue
                                    .completes_after_claim_sets(transition, &missing, &changes),
                                "{quest}: {progress} is independently required"
                            );
                        }
                        for change in changes {
                            stored.insert(change.track, change.after);
                        }
                    }
                    if let Some(finish) = &rule.finish {
                        let transition = match finish.transition.as_deref() {
                            Some(key) => catalogue.transition(key),
                            None => last_claim,
                        }
                        .ok_or("finish")?;
                        assert!(!catalogue.completes_after_claim_sets(transition, &stored, &[]));
                        stored.extend(finish.minimum_tracks.clone());
                        assert!(catalogue.completes_after_claim_sets(transition, &stored, &[]));
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn historical_mint_tracks_name_only_progress_gated_mint_claims() -> Result<(), String> {
        let catalogue = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let catalogue = catalogue.catalogue();
        let tracks: Vec<_> = catalogue
            .historical_mint_tracks("oteryn:quest.skeleton_decoration_quest")
            .collect();
        assert_eq!(
            tracks,
            vec![(
                "oteryn:quest-progress/quest/u8_0/shardsof_ancient_winters/tyrsung/claimed",
                "oteryn:reward-claim.quest.u8_0.shardsof_ancient_winters.tyrsung".to_owned(),
            )]
        );
        // A mint-only set without required progress keeps its ordinary claim path.
        assert_eq!(
            catalogue
                .historical_mint_tracks("oteryn:quest.panpipe_quest")
                .count(),
            0
        );
        Ok(())
    }

    #[test]
    fn unordered_claims_complete_only_after_all_groups() -> Result<(), String> {
        let catalogue = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let catalogue = catalogue.catalogue();
        let mut stored = BTreeMap::new();
        for (index, marker) in ["bear_chest3", "bear_chest1", "bear_chest2"]
            .iter()
            .enumerate()
        {
            let key = format!("oteryn:quest-transition/kv/{marker}/chest");
            let transition = catalogue
                .transition(&key)
                .ok_or("missing Bear Room claim binding")?;
            let changes = catalogue
                .evaluate(transition, &stored, 0)
                .map_err(|e| format!("{e:?}"))?;
            assert_eq!(
                catalogue.completes_after_claim_sets(transition, &stored, &changes),
                index == 2
            );
            for change in changes {
                stored.insert(change.track, change.after);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod journey_predecessor_tests {
    use crate::quest::{authored_bindings::Bindings, loader, npc_rules, reward_callbacks};
    use std::collections::BTreeMap;

    #[test]
    fn cael_and_eleonore_predecessors_resume_the_authored_routes() -> Result<(), String> {
        let empty = Bindings::parse_documents(&[])?;
        let previous = loader::load_embedded_quest_state_with_bindings("content-1", &empty)
            .map_err(|error| format!("{error:?}"))?;
        let active =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let active = active.catalogue();
        for (quest, transition, saved, now) in [
            (
                "oteryn:quest.the_new_frontier_quest",
                "oteryn:quest-reward/l2-cael-tome-2",
                "oteryn:quest-progress/quest/u8_54/the_new_frontier/tomeof_knowledge",
                72_000,
            ),
            (
                "oteryn:quest.the_shattered_isles_quest",
                "oteryn:quest-callback/authored-shattered-isles-ring",
                "oteryn:quest-progress/quest/u7_8/the_shattered_isles/the_governor_daughter",
                0,
            ),
        ] {
            let pin = previous.catalogue().definition_hash(quest).ok_or(quest)?;
            assert_ne!(active.definition_hash(quest), Some(pin));
            let mut progress = npc_rules::legacy_defaults(active, quest, &pin)
                .ok_or_else(|| format!("published pin for {quest}"))?
                .clone();
            progress.insert(saved.to_owned(), 1);
            let transition = active.transition(transition).ok_or(transition)?;
            if now != 0 {
                assert!(matches!(
                    active.evaluate(transition, &progress, now - 1),
                    Err(crate::quest::QuestRefusal::TomeDeliveryCooldown)
                ));
            }
            let changes = active
                .evaluate(transition, &progress, now)
                .map_err(|error| format!("{quest}: {error:?}"))?;
            assert!(
                changes
                    .iter()
                    .any(|change| change.track == saved && change.after == 2)
            );
            assert!(npc_rules::legacy_defaults(active, quest, &[0; 32]).is_none());
        }
        Ok(())
    }

    #[test]
    fn ape_city_restores_amphorae_and_refreshes_an_expired_window() -> Result<(), String> {
        let active =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let active = active.catalogue();
        let prefix = "oteryn:quest-progress/chosen/ape-city/";
        let window = format!("{prefix}amphora-window");
        for number in 1..=4 {
            let key = format!("oteryn:quest-callback/authored-ape-city-amphora-{number}");
            let callback = active
                .authored_bindings()
                .ok_or("authored quests")?
                .world_callbacks()
                .find(|callback| callback.key == key)
                .ok_or_else(|| key.clone())?;
            assert_eq!(callback.effects.reset_after_ms, Some(300_000));
            assert_eq!(callback.effects.transform, Some(4996));
            let transition = active.transition(&key).ok_or(key)?;
            let saved = BTreeMap::from([
                (format!("{prefix}stage"), 11),
                (format!("{prefix}amphora-{number}"), 1),
                (window.clone(), 1000),
            ]);
            let updated = active
                .evaluate(transition, &saved, 1301)
                .map_err(|error| format!("retry: {error:?}"))?;
            assert!(
                updated
                    .iter()
                    .any(|change| change.track == window && change.after == 1301)
            );
        }
        Ok(())
    }

    #[test]
    fn koshei_tomb_admits_a_character_with_the_pre_journey_quest_pin() -> Result<(), String> {
        let empty = Bindings::parse_documents(&[])?;
        let previous = loader::load_embedded_quest_state_with_bindings("content-1", &empty)
            .map_err(|error| format!("{error:?}"))?;
        let active =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let quest = "oteryn:quest.koshei_the_deathless_quest";
        let pin = previous
            .catalogue()
            .definition_hash(quest)
            .ok_or("old Koshei pin")?;
        let catalogue = active.catalogue();
        assert_ne!(catalogue.definition_hash(quest), Some(pin));
        let published = super::super::published_quest_pins::hash(
            b"1a1c543dbe511c3a5654d1385956224b7323243ace53fa5eb142e676361fc420",
        );
        for predecessor in [pin, published] {
            assert_eq!(
                npc_rules::legacy_defaults(catalogue, quest, &predecessor),
                Some(&BTreeMap::new())
            );
        }
        let transition = catalogue
            .transition("oteryn:quest-callback/koshei/tomb-entry")
            .ok_or("tomb entry")?;
        let stored = BTreeMap::from([
            (
                "oteryn:quest-progress/chosen-source/koshei_the_deathless_quest/s1".into(),
                4,
            ),
            ("oteryn:quest-progress/qnpcfx/koshei/amulet".into(), 2),
        ]);
        assert!(catalogue.evaluate(transition, &stored, 0).is_ok());
        Ok(())
    }

    #[test]
    fn riddler_source_program_is_admitted_with_the_authored_paradox_route() -> Result<(), String> {
        let active =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let source = npc_rules::NpcRuleCatalog::runtime().map_err(|error| error.to_string())?;
        assert!(
            source
                .admitted_for_npc("oteryn:npc.riddler", active.catalogue())
                .map_err(|error| error.to_string())?
                .is_some()
        );
        Ok(())
    }

    #[test]
    fn paradox_story_resumes_when_the_saved_character_has_no_hugo_mirror() -> Result<(), String> {
        let active =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = active.catalogue();
        let callbacks = reward_callbacks::load()?;
        let story = "oteryn:quest-progress/l6/paradox/story";
        let hugo = "oteryn:quest-progress/quest/u7_24/the_paradox_tower/the_feared_hugo";
        for (npc, stage) in [("zoltan", 1), ("padreia", 2), ("lubo", 3)] {
            let key = format!("oteryn:quest-reward/l6-paradox-{npc}");
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or("story NPC")?;
            let transition = catalogue
                .transition(&callback.key)
                .ok_or("story transition")?;
            let stored = BTreeMap::from([(story.into(), stage)]);
            let changes = catalogue
                .evaluate(transition, &stored, 0)
                .map_err(|error| format!("{error:?}"))?;
            assert!(
                changes
                    .iter()
                    .any(|change| change.track == hugo && change.after == stage + 1)
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod mint_authority_tests {
    use super::*;
    #[test]
    fn engclaim_m35_completion_document_refuses_missing_duplicate_and_unknown_members() {
        for text in [
            r#"{"oteryn:quest.test":{"groups":[],"mint_only":true}}"#,
            r#"{"oteryn:quest.test":{"groups":[[]],"mint_only":true}}"#,
            r#"{"oteryn:quest.test":{"groups":[["kv/a"],["kv/a"]],"mint_only":true}}"#,
            r#"{"oteryn:quest.test":{"groups":[["kv/a.b"],["kv/a/b"]],"mint_only":true}}"#,
            r#"{"oteryn:quest.test":{"groups":[["kv/a"]],"invented_grant":true}}"#,
            r#"{"oteryn:quest.test":{"groups":[["bad marker"]],"mint_only":true}}"#,
        ] {
            assert!(parse(text).is_err(), "{text}");
        }
    }
    #[test]
    fn engclaim_m35_required_members_are_bound_without_changing_legacy_encoding()
    -> Result<(), String> {
        let mut rule = CompletionSet {
            groups: vec![vec!["kv/a".into()], vec!["kv/b".into()]],
            mint_only: false,
            finish: None,
            required_progress: BTreeMap::new(),
        };
        assert_eq!(
            serde_json::to_string(&rule).map_err(|e| e.to_string())?,
            r#"{"groups":[["kv/a"],["kv/b"]]}"#
        );
        rule.mint_only = true;
        let original = member_transition("oteryn:quest.test", "kv/a", &rule)?;
        rule.groups[1].push("kv/c".into());
        assert_ne!(
            member_transition("oteryn:quest.test", "kv/a", &rule)?,
            original
        );
        Ok(())
    }
}
