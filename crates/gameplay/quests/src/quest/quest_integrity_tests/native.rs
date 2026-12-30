use super::{Finding, TestResult, array_field, finding, indexed_records, repository, text_field};
use crate::quest::authored_bindings::BoundQuest;
use crate::quest::{
    QuestComparison, QuestEffectKind, QuestStateCatalogue, QuestTrackChange, QuestTransition,
};
use serde_json::Value;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashSet, VecDeque};

pub(super) struct Content {
    definitions: BTreeSet<String>,
}

impl Content {
    pub(super) fn load(items: BTreeSet<String>) -> TestResult<Self> {
        let mut definitions = items;
        for (index, pointer) in [
            (
                "content/creatures/definitions/index.json",
                "/definition/identity/key",
            ),
            (
                "content/npcs/definitions/index.json",
                "/declaration/identity/key",
            ),
        ] {
            indexed_records(index, |row| {
                definitions.insert(text_field(row, pointer)?.to_owned());
                Ok(())
            })?;
        }
        let supplemental: Value = serde_json::from_slice(&std::fs::read(
            repository().join("content/creatures/definitions/spell-native-profiles.json"),
        )?)?;
        for row in array_field(&supplemental, "/records")? {
            definitions.insert(text_field(row, "/profile/target/key")?.to_owned());
        }
        Ok(Self { definitions })
    }

    pub(super) fn check(&self, owner: &str, value: &Value, findings: &mut Vec<Finding>) {
        match value {
            Value::Array(entries) => {
                for entry in entries {
                    self.check(owner, entry, findings);
                }
            }
            Value::Object(fields) => {
                for (name, field) in fields {
                    // Donor citations are not arguments to a live content lookup.
                    if name != "source" && name != "sources" {
                        self.check(owner, field, findings);
                    }
                }
            }
            Value::String(key)
                if ["oteryn:item.", "oteryn:creature.", "oteryn:npc."]
                    .iter()
                    .any(|prefix| key.starts_with(prefix))
                    && !self.definitions.contains(key) =>
            {
                findings.push(finding(
                    "unknown-native-reference",
                    format!("{owner}/{key}"),
                ));
            }
            _ => {}
        }
    }
}

pub(super) fn check_tracks(
    binding: &BoundQuest,
    catalogue: &QuestStateCatalogue,
    findings: &mut Vec<Finding>,
) {
    for track in &binding.tracks {
        if !catalogue.track(&track.key).is_some_and(|lowered| {
            lowered.quest == binding.quest
                && (lowered.initial, lowered.min, lowered.max)
                    == (track.initial, track.minimum, track.maximum)
        }) {
            findings.push(finding("storage-owner-or-bounds", &track.key));
        }
    }
}

// Explore the storage projection of the compiled catalogue. Physical ingress
// and operation-specific predicates require a dispatch journey.
pub(super) fn check_stage_reachability(
    binding: &BoundQuest,
    catalogue: &QuestStateCatalogue,
    findings: &mut Vec<Finding>,
) -> TestResult {
    let mut by_stage = BTreeMap::new();
    for stage in &binding.stages {
        if stage.is_native_encounter() {
            continue;
        }
        let mut keys = Vec::new();
        for declared in stage.transitions(&binding.quest)? {
            if catalogue.transition(&declared.key).is_some() {
                keys.push(declared.key);
            } else {
                findings.push(finding(
                    "unmounted-transition",
                    format!("{}/{}", stage.key, declared.key),
                ));
            }
        }
        by_stage.insert(&stage.key, keys);
    }
    let candidates: Vec<_> = catalogue
        .transitions
        .values()
        .filter(|transition| transition.quest == binding.quest)
        .collect();
    // Project out independent legacy side quests. Include all writers of a
    // relevant track and recursively include every operand needed by a writer.
    let mut tracks: BTreeSet<_> = binding.tracks.iter().map(|track| &track.key).collect();
    loop {
        let before = tracks.len();
        for transition in &candidates {
            if transition
                .effects
                .iter()
                .any(|effect| tracks.contains(&effect.track))
            {
                tracks.extend(transition.effects.iter().map(|effect| &effect.track));
            }
        }
        if tracks.len() == before {
            break;
        }
    }
    let transitions: Vec<_> = candidates
        .into_iter()
        .filter(|transition| {
            by_stage
                .values()
                .flatten()
                .any(|key| *key == transition.key)
                || transition
                    .effects
                    .iter()
                    .any(|effect| tracks.contains(&effect.track))
        })
        .collect();
    let targets: BTreeSet<_> = by_stage.values().flatten().collect();
    let mut enabled = BTreeSet::new();
    // A guided search proves reachability only: every key it enables has a
    // concrete run. It follows each journey without the product of
    // independent journeys, timed loops and counters that the exact search
    // below enumerates.
    if witness_search(&transitions, catalogue, &targets, &mut enabled) {
        return Ok(());
    }
    let initial = (BTreeMap::new(), START);
    let mut pending = VecDeque::from([initial.clone()]);
    let mut seen = BTreeSet::from([initial]);
    while let Some((state, now)) = pending.pop_front() {
        for &transition in &transitions {
            let earliest = earliest(catalogue, transition, &state, now);
            if let Ok(changes) = catalogue.evaluate(transition, &state, earliest) {
                enabled.insert(&transition.key);
                let next = successor(catalogue, &state, changes);
                if seen.insert((next.clone(), earliest)) {
                    pending.push_back((next, earliest));
                }
            }
        }
        if targets.iter().all(|key| enabled.contains(key)) {
            return Ok(());
        }
        if seen.len() > STATE_LIMIT {
            let missing: Vec<_> = targets
                .iter()
                .filter(|key| !enabled.contains(*key))
                .collect();
            findings.push(finding(
                "storage-graph-state-limit",
                format!("{} {missing:?}", binding.quest),
            ));
            return Ok(());
        }
    }
    for (stage, keys) in by_stage {
        for key in keys {
            if !enabled.contains(&key) {
                findings.push(finding(
                    "unreachable-native-transition",
                    format!("{stage}/{key}"),
                ));
            }
        }
    }
    Ok(())
}

const START: i64 = 1_800_000_000;
const STATE_LIMIT: usize = 10_000;
/// Time passes between player actions; native rules may wait on it unseen.
const WAIT_SECONDS: i64 = 86_400;
const STALL_LIMIT: usize = 2_000;
/// Starting states a goal that joins several journeys is tried from.
const COMBINE_LIMIT: usize = 64;

fn stored(catalogue: &QuestStateCatalogue, state: &BTreeMap<String, i64>, track: &str) -> i64 {
    state
        .get(track)
        .copied()
        .or_else(|| catalogue.track(track).map(|track| track.initial))
        .unwrap_or_default()
}

fn earliest(
    catalogue: &QuestStateCatalogue,
    transition: &QuestTransition,
    state: &BTreeMap<String, i64>,
    now: i64,
) -> i64 {
    transition.effects.iter().fold(now, |earliest, effect| {
        let value = stored(catalogue, state, &effect.track);
        match effect.from {
            QuestComparison::ElapsedAtLeast(seconds) => earliest.max(value.saturating_add(seconds)),
            QuestComparison::ElapsedLessThan(_) => earliest.max(value),
            _ => earliest,
        }
    })
}

fn successor(
    catalogue: &QuestStateCatalogue,
    state: &BTreeMap<String, i64>,
    changes: Vec<QuestTrackChange>,
) -> BTreeMap<String, i64> {
    let mut next = state.clone();
    for change in changes {
        if catalogue
            .track(&change.track)
            .is_some_and(|track| track.initial == change.after)
        {
            next.remove(&change.track);
        } else {
            next.insert(change.track, change.after);
        }
    }
    next
}

// How far a stored value is from satisfying a comparison. `earliest` or a wait
// satisfies the timed comparisons, so they count as met.
fn distance(comparison: QuestComparison, value: i64) -> i64 {
    match comparison {
        QuestComparison::Eq(wanted) => i64::try_from(value.abs_diff(wanted)).unwrap_or(i64::MAX),
        QuestComparison::Ne(unwanted) => i64::from(value == unwanted),
        QuestComparison::Lt(bound) => value.saturating_sub(bound).saturating_add(1).max(0),
        QuestComparison::Le(bound) => value.saturating_sub(bound).max(0),
        QuestComparison::Gt(bound) => bound.saturating_sub(value).saturating_add(1).max(0),
        QuestComparison::Ge(bound) => bound.saturating_sub(value).max(0),
        QuestComparison::Between(low, high) => low
            .saturating_sub(value)
            .max(0)
            .saturating_add(value.saturating_sub(high).max(0)),
        _ => 0,
    }
}

// Whether a value that misses a comparison can still come to meet it through
// what the transitions write to its track.
fn can_meet(comparison: QuestComparison, value: i64, writes: Option<&Writes>) -> bool {
    let Some(writes) = writes else {
        return false;
    };
    let (above, below) = match comparison {
        QuestComparison::Eq(wanted) => (wanted > value, wanted < value),
        QuestComparison::Lt(_) | QuestComparison::Le(_) => (false, true),
        QuestComparison::Gt(_) | QuestComparison::Ge(_) => (true, false),
        QuestComparison::Between(low, high) => (high > value, low < value),
        _ => (true, true),
    };
    writes.any
        || (writes.up && above)
        || (writes.down && below)
        || writes
            .values
            .iter()
            .any(|&written| distance(comparison, written) == 0)
}

// Fires a transition as soon as its timed comparisons allow, or after a wait.
fn fire(
    catalogue: &QuestStateCatalogue,
    transition: &QuestTransition,
    state: &BTreeMap<String, i64>,
    now: i64,
) -> Option<(i64, BTreeMap<String, i64>)> {
    let earliest = earliest(catalogue, transition, state, now);
    [earliest, earliest.saturating_add(WAIT_SECONDS)]
        .into_iter()
        .find_map(|at| {
            let changes = catalogue.evaluate(transition, state, at).ok()?;
            Some((at, successor(catalogue, state, changes)))
        })
}

// The goal and every transition that can change a track the goal reads,
// recursively with the tracks those transitions read. Firing only these leaves
// the other tracks as they were, which is still a concrete run.
fn cone_of_influence<'a>(
    transitions: &[&'a QuestTransition],
    goal: &'a QuestTransition,
) -> Vec<&'a QuestTransition> {
    let writes = |transition: &QuestTransition, tracks: &BTreeSet<&String>| {
        transition.effects.iter().any(|effect| {
            tracks.contains(&effect.track)
                && !matches!(
                    effect.effect,
                    QuestEffectKind::Add(0) | QuestEffectKind::AddWithBinding { delta: 0, .. }
                )
        })
    };
    let mut tracks: BTreeSet<_> = goal.effects.iter().map(|effect| &effect.track).collect();
    loop {
        let before = tracks.len();
        for transition in transitions {
            if writes(transition, &tracks) {
                tracks.extend(transition.effects.iter().map(|effect| &effect.track));
            }
        }
        if tracks.len() == before {
            break;
        }
    }
    transitions
        .iter()
        .copied()
        .filter(|transition| transition.key == goal.key || writes(transition, &tracks))
        .collect()
}

// A greedy search first follows the journeys toward the closest target that
// no run has enabled yet. Each target it misses, such as one behind the second
// of two exclusive branches, then gets a search of its own over its cone of
// influence that continues from every state reached so far. A target that
// needs the ends of several journeys at once finally takes each missing end
// from a run that reached it. Every state it keeps has a concrete run from the
// start, so it proves reachability only.
fn witness_search<'a>(
    transitions: &[&'a QuestTransition],
    catalogue: &QuestStateCatalogue,
    targets: &BTreeSet<&String>,
    enabled: &mut BTreeSet<&'a String>,
) -> bool {
    let goals: Vec<_> = transitions
        .iter()
        .copied()
        .filter(|transition| targets.contains(&transition.key))
        .collect();
    let mut search = Witnesses::new(transitions, catalogue);
    search.explore(transitions, &goals, enabled);
    loop {
        let missing: Vec<_> = goals
            .iter()
            .copied()
            .filter(|goal| !enabled.contains(&goal.key))
            .collect();
        for &goal in &missing {
            if !enabled.contains(&goal.key) {
                // A long journey may spend the first search's expansions.
                search.budget = STATE_LIMIT;
                search.explore(&cone_of_influence(transitions, goal), &[goal], enabled);
            }
        }
        let left = goals
            .iter()
            .filter(|goal| !enabled.contains(&goal.key))
            .count();
        if left == 0 || left == missing.len() {
            break;
        }
    }
    for &goal in &goals {
        if !enabled.contains(&goal.key) {
            search.combine(goal, enabled);
        }
    }
    targets.iter().all(|key| enabled.contains(key))
}

/// What a quest's transitions can write to a track: constants, steps up or
/// down, or any value (a clock or a native rule).
#[derive(Default)]
struct Writes {
    values: BTreeSet<i64>,
    up: bool,
    down: bool,
    any: bool,
}

/// A reached state: its values, the time of its last change and the step that
/// reached it from an earlier state.
type Reached<'a> = (
    BTreeMap<String, i64>,
    i64,
    Option<(usize, &'a QuestTransition)>,
);

struct Witnesses<'c, 'a> {
    catalogue: &'c QuestStateCatalogue,
    writes: BTreeMap<&'a str, Writes>,
    reached: Vec<Reached<'a>>,
    /// Expansions left in the current search.
    budget: usize,
}

impl<'c, 'a> Witnesses<'c, 'a> {
    fn new(transitions: &[&'a QuestTransition], catalogue: &'c QuestStateCatalogue) -> Self {
        let mut writes = BTreeMap::<_, Writes>::new();
        for effect in transitions
            .iter()
            .flat_map(|transition| &transition.effects)
        {
            let track = writes.entry(effect.track.as_str()).or_default();
            match effect.effect {
                QuestEffectKind::Set(value)
                | QuestEffectKind::SetIf { value, .. }
                | QuestEffectKind::SetWithBinding { value, .. }
                | QuestEffectKind::SetWhenAtLeast { value, .. }
                | QuestEffectKind::RaiseTo(value)
                | QuestEffectKind::RaiseToWithBinding { value, .. } => {
                    track.values.insert(value);
                }
                QuestEffectKind::Add(delta) | QuestEffectKind::AddWithBinding { delta, .. } => {
                    track.up |= delta > 0;
                    track.down |= delta < 0;
                }
                QuestEffectKind::AddAtLeast { delta, minimum } => {
                    track.values.insert(minimum);
                    track.up |= delta > 0;
                    track.down |= delta < 0;
                }
                _ => track.any = true,
            }
        }
        Self {
            catalogue,
            writes,
            reached: vec![(BTreeMap::new(), START, None)],
            budget: STATE_LIMIT,
        }
    }

    // How far a state is from enabling a goal; `None` when a comparison it
    // misses can no longer be met.
    fn gap(&self, goal: &QuestTransition, state: &BTreeMap<String, i64>) -> Option<i64> {
        goal.effects.iter().try_fold(0, |total: i64, effect| {
            let value = stored(self.catalogue, state, &effect.track);
            let distance = distance(effect.from, value);
            (distance == 0 || can_meet(effect.from, value, self.writes.get(effect.track.as_str())))
                .then(|| total.saturating_add(distance))
        })
    }

    // The distance to the closest goal not enabled yet that the state can
    // still reach.
    fn closest(
        &self,
        goals: &[&QuestTransition],
        state: &BTreeMap<String, i64>,
        enabled: &BTreeSet<&String>,
    ) -> Option<i64> {
        goals
            .iter()
            .filter(|goal| !enabled.contains(&goal.key))
            .filter_map(|goal| self.gap(goal, state))
            .min()
    }

    // Greedy best-first search over `transitions` from every state reached so
    // far, toward the closest goal not enabled yet. States are told apart by
    // the values of the tracks these transitions touch, a set clock by its
    // elapsed time capped at the longest timed comparison, so a repeated timed
    // loop adds no state. It stops once every goal is enabled, the budget is
    // spent or after STALL_LIMIT expansions that enable no new goal.
    fn explore(
        &mut self,
        transitions: &[&'a QuestTransition],
        goals: &[&QuestTransition],
        enabled: &mut BTreeSet<&'a String>,
    ) {
        let catalogue = self.catalogue;
        let effects = || {
            transitions
                .iter()
                .flat_map(|transition| &transition.effects)
        };
        let tracks: BTreeSet<_> = effects().map(|effect| effect.track.as_str()).collect();
        let clocks: BTreeSet<_> = effects()
            .filter(|effect| {
                matches!(
                    effect.from,
                    QuestComparison::ElapsedAtLeast(_) | QuestComparison::ElapsedLessThan(_)
                ) || matches!(
                    effect.effect,
                    QuestEffectKind::SetNow
                        | QuestEffectKind::SetNowWithBinding { .. }
                        | QuestEffectKind::AdvanceRewardClock { .. }
                )
            })
            .map(|effect| effect.track.as_str())
            .collect();
        let horizon = effects()
            .filter_map(|effect| match effect.from {
                QuestComparison::ElapsedAtLeast(seconds)
                | QuestComparison::ElapsedLessThan(seconds) => Some(seconds),
                _ => None,
            })
            .max()
            .unwrap_or_default();
        let facts = |state: &BTreeMap<String, i64>, now: i64| -> Vec<i64> {
            tracks
                .iter()
                .map(|&track| {
                    let value = stored(catalogue, state, track);
                    match (clocks.contains(track), value) {
                        (true, 0) => -1,
                        (true, _) => now.saturating_sub(value).clamp(0, horizon),
                        (false, _) => value,
                    }
                })
                .collect()
        };
        let mut open: BinaryHeap<_> = self
            .reached
            .iter()
            .enumerate()
            .filter_map(|(id, (state, _, _))| {
                Some(Reverse((self.closest(goals, state, enabled)?, id)))
            })
            .collect();
        let (mut seen, mut expanded) = (HashSet::new(), HashSet::new());
        let mut stall = 0;
        while let Some(Reverse((estimate, id))) = open.pop() {
            if goals.iter().all(|goal| enabled.contains(&goal.key)) {
                return;
            }
            // Enabled goals leave the estimate, so a queued one can only be low.
            match self.closest(goals, &self.reached[id].0, enabled) {
                Some(current) if current > estimate => {
                    open.push(Reverse((current, id)));
                    continue;
                }
                Some(_) => {}
                None => continue,
            }
            let (state, now) = (self.reached[id].0.clone(), self.reached[id].1);
            if !expanded.insert(facts(&state, now)) {
                continue;
            }
            if self.budget == 0 || stall == STALL_LIMIT {
                return;
            }
            self.budget -= 1;
            stall += 1;
            for &transition in transitions {
                let Some((at, next)) = fire(catalogue, transition, &state, now) else {
                    continue;
                };
                if enabled.insert(&transition.key)
                    && goals.iter().any(|goal| goal.key == transition.key)
                {
                    stall = 0;
                }
                if seen.insert(facts(&next, at)) {
                    if let Some(estimate) = self.closest(goals, &next, enabled) {
                        open.push(Reverse((estimate, self.reached.len())));
                    }
                    self.reached.push((next, at, Some((id, transition))));
                }
            }
        }
    }

    // Starts from a reached state and, for each comparison of the goal it misses,
    // replays the run to the first state that meets it. A missing step may no longer
    // fit the closest state, so every set of missed comparisons gives its closest
    // state a turn, the nearest first.
    fn combine(&mut self, goal: &'a QuestTransition, enabled: &mut BTreeSet<&'a String>) {
        let catalogue = self.catalogue;
        let mut starts = BTreeMap::<Vec<bool>, (i64, usize)>::new();
        for (id, (state, _, _)) in self.reached.iter().enumerate() {
            let Some(gap) = self.gap(goal, state) else {
                continue;
            };
            let met = goal
                .effects
                .iter()
                .map(|effect| distance(effect.from, stored(catalogue, state, &effect.track)) == 0)
                .collect();
            let start = starts.entry(met).or_insert((gap, id));
            *start = (*start).min((gap, id));
        }
        let mut starts: Vec<_> = starts.into_values().collect();
        starts.sort_unstable();
        for (_, id) in starts.into_iter().take(COMBINE_LIMIT) {
            // Effect order is not action order. Candra must receive the water
            // before the pearl is collected, even though the pearl guard comes first.
            // A donor run may also enter a journey by a jump from another value, so
            // the last turns fire every step that still changes the base state.
            for (reverse, jumps) in [(false, false), (true, false), (false, true), (true, true)] {
                if self.combine_from(id, goal, enabled, reverse, jumps) {
                    return;
                }
            }
        }
    }

    fn combine_from(
        &mut self,
        mut id: usize,
        goal: &'a QuestTransition,
        enabled: &mut BTreeSet<&'a String>,
        reverse: bool,
        jumps: bool,
    ) -> bool {
        let catalogue = self.catalogue;
        for index in 0..goal.effects.len() {
            let effect = &goal.effects[if reverse {
                goal.effects.len() - 1 - index
            } else {
                index
            }];
            let meets = |state: &BTreeMap<String, i64>| {
                distance(effect.from, stored(catalogue, state, &effect.track)) == 0
            };
            if !meets(&self.reached[id].0)
                && let Some(donor) =
                    (0..self.reached.len()).find(|&donor| meets(&self.reached[donor].0))
            {
                id = self.replay(id, donor, enabled, jumps);
            }
        }
        let (state, now, _) = &self.reached[id];
        let fires = fire(catalogue, goal, state, *now).is_some();
        if fires {
            enabled.insert(&goal.key);
        }
        fires
    }

    // Replays on state `base` each step of the run to `donor` whose changed
    // tracks still hold the values that step saw, so the steps of other
    // journeys and those `base` already took are left out. Each step is
    // evaluated again, so the last state, which it returns, has a concrete run.
    // With `jumps` a step is left out only when `base` already holds its results.
    fn replay(
        &mut self,
        base: usize,
        donor: usize,
        enabled: &mut BTreeSet<&'a String>,
        jumps: bool,
    ) -> usize {
        let catalogue = self.catalogue;
        let mut steps = Vec::new();
        let mut after = donor;
        while let Some((before, transition)) = self.reached[after].2 {
            steps.push((before, after, transition));
            after = before;
        }
        let mut id = base;
        for (before, after, transition) in steps.into_iter().rev() {
            let (old, new, state) = (
                &self.reached[before].0,
                &self.reached[after].0,
                &self.reached[id].0,
            );
            let unchanged = old.keys().chain(new.keys()).all(|track| {
                let value = stored(catalogue, old, track);
                value == stored(catalogue, new, track) || value == stored(catalogue, state, track)
            });
            let changes_base = jumps
                && old.keys().chain(new.keys()).any(|track| {
                    let value = stored(catalogue, new, track);
                    value != stored(catalogue, old, track)
                        && value != stored(catalogue, state, track)
                });
            if !unchanged && !changes_base {
                continue;
            }
            if let Some((at, next)) = fire(catalogue, transition, state, self.reached[id].1) {
                enabled.insert(&transition.key);
                self.reached.push((next, at, Some((id, transition))));
                id = self.reached.len() - 1;
            }
        }
        id
    }
}

pub(super) fn check_admission_and_rewards(
    recipe: &Value,
    binding: &BoundQuest,
    catalogue: &QuestStateCatalogue,
    findings: &mut Vec<Finding>,
) -> TestResult {
    use crate::quest::authored_bindings::Trigger;

    let first = recipe["stages"]
        .as_array()
        .and_then(|stages| stages.first())
        .ok_or("recipe start stage")?;
    if let Some(stage) = binding
        .stages
        .iter()
        .find(|stage| first["key"] == stage.key)
    {
        let requirements = &recipe["requirements"];
        let wanted_level = requirements["min_level"]
            .as_u64()
            .ok_or("recipe minimum level")?;
        let wanted_premium = requirements["premium"]
            .as_bool()
            .ok_or("recipe premium gate")?;
        let wanted_promotion = requirements["prerequisites"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|requirement| requirement == "Vocation promotion");
        let level = u64::from(
            binding
                .admission
                .as_ref()
                .map_or(0, |gate| gate.minimum_level),
        );
        let premium = binding.admission.as_ref().is_some_and(|gate| gate.premium);
        let mut check = |local_level: u32, local_premium, promotion| {
            let level = level.max(u64::from(local_level));
            if level.max(1) != wanted_level.max(1) {
                findings.push(finding("entry-level-mismatch", &stage.key));
            }
            if (premium || local_premium) != wanted_premium {
                findings.push(finding("entry-premium-mismatch", &stage.key));
            }
            if promotion != wanted_promotion {
                findings.push(finding("entry-vocation-promotion-mismatch", &stage.key));
            }
        };
        match &stage.trigger {
            Trigger::NpcDialogue {
                callback,
                alternatives,
            } => {
                let initial = BTreeMap::new();
                let alternate_openings = alternatives.iter().filter(|alternative| {
                    // A stage may also bundle its later check-ins. Only alternatives
                    // open at initial progress can bypass the primary entry gate.
                    catalogue
                        .transition(&alternative.key)
                        .is_some_and(|transition| {
                            catalogue
                                .evaluate(transition, &initial, 1_800_000_000)
                                .is_ok()
                        })
                        && alternative.requires.iter().all(|requirement| {
                            catalogue
                                .track(&requirement.track)
                                .is_none_or(|track| track.quest != binding.quest)
                                || requirement.holds(catalogue, &initial)
                        })
                });
                for callback in std::iter::once(callback.as_ref()).chain(alternate_openings) {
                    check(
                        callback.minimum_level.unwrap_or_default().max(
                            callback
                                .requirements
                                .as_ref()
                                .map_or(0, |requirements| requirements.min_level),
                        ),
                        callback.requires_premium
                            || callback
                                .requirements
                                .as_ref()
                                .is_some_and(|requirements| requirements.premium),
                        false,
                    );
                }
            }
            Trigger::MapUse { callback } | Trigger::StepIn { callback } => {
                let character = callback.character_requirements.as_ref();
                let admission = callback.admission.as_ref();
                check(
                    callback.minimum_level.unwrap_or_default(),
                    callback.requires_premium
                        || callback.premium_required
                        || character.is_some_and(|gate| gate.premium)
                        || admission.is_some_and(|gate| gate.premium),
                    character.is_some_and(|gate| gate.promoted)
                        || admission.is_some_and(|gate| gate.promotion),
                );
            }
            _ => check(0, false, false),
        }
    }
    if recipe["repeat"]["kind"] == "once" {
        for stage in binding.stages.iter().filter(|stage| stage.completes) {
            let recurring_payout = match &stage.trigger {
                Trigger::NpcDialogue {
                    callback,
                    alternatives,
                } => std::iter::once(callback.as_ref())
                    .chain(alternatives)
                    .any(recurring_item_payout),
                Trigger::CarriedUse { callback } => recurring_item_payout(callback),
                Trigger::MapUse { callback } | Trigger::StepIn { callback } => {
                    callback.effects.item_reward_per_use
                        || callback.effects.item_reward_cycle.is_some()
                }
                _ => false,
            };
            if recurring_payout {
                findings.push(finding("recurring-once-only-terminal-reward", &stage.key));
            }
        }
    }
    Ok(())
}

fn recurring_item_payout(callback: &crate::quest::reward_callbacks::RewardCallback) -> bool {
    (callback.give.is_some() || !callback.weighted_rewards.is_empty())
        && (callback.repeatable
            || callback.per_occurrence_mint
            || callback.is_paid_exchange()
            || callback.counter.is_some())
}
