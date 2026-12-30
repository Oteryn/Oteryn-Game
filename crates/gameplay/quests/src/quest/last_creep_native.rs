//! Last Creep Standing uses the retained Oteryn arena and its exact disguise items.
use super::world_callbacks::{Callback, NativeSelector, Position, Selector, Storage, Trigger};
use serde::Deserialize;
use std::sync::OnceLock;

// The arena descriptor is generated and independently pinned. Keep the trial
// schedule and the admission checks outside its source capture.
super::const_facts::facts!(include_str!("../../../../../content/quests/last-creep-trial.json"),
    quest: Key,
    start: Key,
    finish: Key,
    claim: Key,
    report: Key,
    reward_prefix: Key,
    period_seconds: i64,
    notice_seconds: i64,
    notice_text: Key,
    play_seconds: i64,
    premium_entry: bool,
    respawn_rate: i32,
    first_day: i32,
    final_day: i32,
    save_hour: i32,
    excluded_months: [i32; 3],
    stage_prefix: Key,
    callback_prefix: Key,
    first_stage: usize,
    claim_stage: usize,
    last_stage: usize,
    appearances: [u16; 8],
    item: u16,
    ground: u16,
    portal_appearance: u16,
    start_appearance: u16,
    ring: Key,
    count: u16,
    ordinal: u8,
    use_range: u8,
    use_effect: u16,
    speech_type: u8,
    start_message: Key,
    mastered_message: Key,
    matched_message: Key,
    claim_message: Key,
    refusal_message: Key,
    disguise_message: Key,
    condition_prefix: Key,
    start_suffix: Key,
    return_suffix: Key,
    exit_suffix: Key,
    winner_suffix: Key,

);

pub const QUEST: &str = DATA.quest;
pub const START: &str = DATA.start;
pub const FINISH: &str = DATA.finish;
pub const CLAIM: &str = DATA.claim;
pub const REPORT: &str = DATA.report;
const REWARD_PREFIX: &str = DATA.reward_prefix;

#[derive(Clone, Copy)]
pub struct CompetitiveTrial {
    pub key: &'static str,
    pub period_seconds: i64,
    pub notice_seconds: i64,
    pub notice_text: &'static str,
    pub play_seconds: i64,
    /// Relative spawn rate in percent.
    pub respawn_rate: i32,
    pub first_day: i32,
    pub final_day: i32,
    pub save_hour: i32,
    pub excluded_months: &'static [i32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Round {
    pub starts: i64,
    pub closes: i64,
}

impl CompetitiveTrial {
    pub fn round(self, now: i64, first_start: i64, event_end: i64) -> Option<Round> {
        if self.period_seconds <= 0
            || self.play_seconds <= 0
            || !(first_start..event_end).contains(&now)
        {
            return None;
        }
        let elapsed = now.checked_sub(first_start)?;
        let starts = now - elapsed % self.period_seconds;
        let closes = starts.saturating_add(self.play_seconds).min(event_end);
        (now < closes).then_some(Round { starts, closes })
    }
}

pub const TRIAL: CompetitiveTrial = CompetitiveTrial {
    key: QUEST,
    period_seconds: DATA.period_seconds,
    notice_seconds: DATA.notice_seconds,
    notice_text: DATA.notice_text,
    play_seconds: DATA.play_seconds,
    respawn_rate: DATA.respawn_rate,
    first_day: DATA.first_day,
    final_day: DATA.final_day,
    save_hour: DATA.save_hour,
    excluded_months: &DATA.excluded_months,
};

pub fn form_tracks() -> impl Iterator<Item = String> {
    (DATA.first_stage + 1..DATA.claim_stage).map(stage)
}

const EMBEDDED: &str = include_str!("../../../../../content/quests/last-creep-native.json");

#[derive(Debug, Deserialize)]
pub struct Form {
    pub slug: String,
    pub condition: String,
    pub appearance: u16,
    pub order: i64,
    pub previous: String,
    pub stage: String,
    pub portal: Position,
    pub marker: Position,
    pub callback: String,
}
#[derive(Debug, Deserialize)]
pub struct Document {
    schema: u8,
    basis: String,
    quest: String,
    source_equivalence: bool,
    visual_binding: String,
    pub item: u16,
    pub ground: u16,
    pub portal_appearance: u16,
    pub central: Position,
    pub safe: Position,
    pub return_portal: Position,
    pub exit_portal: Position,
    pub start: Position,
    pub outside: Position,
    pub start_appearance: u16,
    pub forms: Vec<Form>,
    pub sources: Vec<String>,
}

pub fn document() -> Result<&'static Document, String> {
    static DOCUMENT: OnceLock<Result<Document, String>> = OnceLock::new();
    DOCUMENT
        .get_or_init(|| {
            let document: Document = serde_json::from_str(EMBEDDED).map_err(|e| e.to_string())?;
            let ids = DATA.appearances;
            if document.schema != 1
                || document.basis != "CHOSEN_OTERYN_APPROXIMATION"
                || document.quest != QUEST
                || document.source_equivalence
                || document.visual_binding != "CHOSEN_OTERYN_ITEM_EXACT_DUMMY_IDS"
                || document.item != DATA.item
                || document.ground != DATA.ground
                || document.portal_appearance != DATA.portal_appearance
                || document.start_appearance != DATA.start_appearance
                || document.forms.len() != ids.len()
                || DATA.first_stage + ids.len() + 1 != DATA.claim_stage
                || DATA.claim_stage > DATA.last_stage
                || document
                    .forms
                    .iter()
                    .map(|form| &form.callback)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    != ids.len()
                || document.sources.is_empty()
                || document
                    .forms
                    .iter()
                    .zip(ids)
                    .enumerate()
                    .any(|(i, (form, id))| {
                        form.appearance != id
                            || form.order != i as i64 + 1
                            || form.previous != stage(DATA.first_stage + i)
                            || form.stage != stage(DATA.first_stage + i + 1)
                            || form.callback != callback_key(&form.slug)
                            || form.condition
                                != format!(
                                    "{}{}",
                                    DATA.condition_prefix,
                                    form.slug.replace('-', "_")
                                )
                    })
            {
                return Err("invalid chosen Last Creep descriptor".into());
            }
            Ok(document)
        })
        .as_ref()
        .map_err(Clone::clone)
}
fn stage(number: usize) -> String {
    format!("{}{number}", DATA.stage_prefix)
}
fn callback_key(suffix: &str) -> String {
    format!("{}{suffix}", DATA.callback_prefix)
}
fn state(track: String, minimum: i64, maximum: i64, set: i64, preserve: bool) -> Storage {
    Storage {
        set_if: None,
        add: None,
        read_only: false,
        track,
        minimum,
        maximum,
        set,
        preserve,
        increment: false,
        at_least: false,
    }
}
fn callback(
    document: &Document,
    suffix: &str,
    trigger: Trigger,
    position: Position,
    appearance: u16,
    destination: Position,
) -> Callback {
    Callback {
        step_requirements: None,
        use_range: DATA.use_range,
        disguise: None,
        remote_teleport: None,
        state_operations: Vec::new(),
        completes: false,
        premium_required: false,
        present: Vec::new(),
        required_travel: Vec::new(),
        failure_teleport: None,
        item_reward: None,
        reward_bundle: false,
        achievements: Vec::new(),
        activation: None,
        requirements: None,
        track_initials: Default::default(),
        character_requirements: None,
        required_completed_quests: Vec::new(),
        requires_premium: false,
        admission: None,
        key: callback_key(suffix),
        quest: QUEST.into(),
        trigger,
        actor_kind: Default::default(),
        selector: Selector {
            target_definition: None,
            position_aliases: Vec::new(),
            ordinal: None,
            native: Some(NativeSelector {
                position,
                ordinal: DATA.ordinal,
                appearance,
            }),
            position: None,
            unique: None,
            action: None,
            appearance: None,
        },
        lever: None,
        reversible: false,
        opening_only: false,
        requires_world_admission: false,
        passages: Vec::new(),
        teleport: Some(destination),
        facing: None,
        effects: Default::default(),
        storage: Vec::new(),
        state_ops: Vec::new(),
        world_requirements: Vec::new(),
        minimum_level: None,
        world_change: None,
        experience: None,
        monk_reward: None,
        offerings: Vec::new(),
        item_on_target: None,
        return_on_failure: true,
        failure_message: None,
        success_message: None,
        native_rule: None,
        sources: document.sources.clone(),
    }
}

pub fn callbacks() -> Result<Vec<Callback>, String> {
    let document = document()?;
    let mut result = Vec::with_capacity(document.forms.len() + 4);
    let mut start = callback(
        document,
        DATA.start_suffix,
        Trigger::Use,
        document.start,
        document.start_appearance,
        document.central,
    );
    start.requires_premium = DATA.premium_entry;
    start.storage = vec![state(stage(DATA.first_stage), 1, 1, 0, true)];
    start.item_on_target = Some(super::world_callbacks::ItemOnTarget {
        source_fluid_subtype: None,
        on_step: false,
        target_remove: false,
        selected_instance: false,
        ingredients: Vec::new(),
        item: format!("oteryn:item.tibia.i{}", document.item),
        count: DATA.count,
        reusable: true,
        alternatives: Vec::new(),
        replacement: None,
        target_replacement: None,
    });
    start.success_message = Some(DATA.start_message.into());
    result.push(start);
    for (index, form) in document.forms.iter().enumerate() {
        let mut portal = callback(
            document,
            &form.slug,
            Trigger::StepIn,
            form.portal,
            document.portal_appearance,
            document.safe,
        );
        portal.storage = vec![
            state(form.previous.clone(), 1, 1, 0, true),
            state(form.stage.clone(), 0, 0, 1, false),
        ];
        portal.effects.requires_item_disguise =
            Some(super::world_callbacks::ItemDisguiseRequirement {
                item: format!("oteryn:item.tibia.i{}", form.appearance),
                condition: form.condition.clone(),
            });
        portal.success_message = Some(if index + 1 == document.forms.len() {
            DATA.mastered_message.into()
        } else {
            DATA.matched_message.into()
        });
        result.push(portal);
    }
    for (suffix, position, destination) in [
        (DATA.return_suffix, document.return_portal, document.central),
        (DATA.exit_suffix, document.exit_portal, document.outside),
    ] {
        let mut leave = callback(
            document,
            suffix,
            Trigger::StepIn,
            position,
            document.portal_appearance,
            destination,
        );
        leave.effects.restore_disguise = true;
        result.push(leave);
    }
    let mut claim = callback(
        document,
        DATA.winner_suffix,
        Trigger::Use,
        document.return_portal,
        document.portal_appearance,
        document.safe,
    );
    claim.teleport = None;
    claim.storage = vec![
        state(stage(DATA.claim_stage - 1), 1, 1, 0, true),
        state(stage(DATA.claim_stage), 0, 0, 1, false),
    ];
    claim.item_reward = Some(super::reward_callbacks::ItemReward {
        item: DATA.ring.into(),
        count: DATA.count,
        premium: false,
        contents: Vec::new(),
        key_number: None,
        backpack_outputs: Vec::new(),
        text: None,
        additional: Vec::new(),
    });
    claim.success_message = Some(DATA.claim_message.into());
    claim.failure_message = Some(DATA.refusal_message.into());
    result.push(claim);
    super::world_callbacks::validate_callbacks(&result)?;
    Ok(result)
}

#[derive(Clone, Copy, Debug)]
pub struct NativeBinding {
    pub position: Position,
    pub ordinal: u8,
    pub appearance: u16,
    /// None is intentional: these are chosen portal visuals, not raw native teleports.
    pub raw_destination: Option<Position>,
}
pub fn native_binding(key: &str) -> Option<NativeBinding> {
    let document = document().ok()?;
    let (position, appearance) = if key == START {
        (document.start, document.start_appearance)
    } else if key == callback_key(DATA.return_suffix) || key == CLAIM {
        (document.return_portal, document.portal_appearance)
    } else if key == callback_key(DATA.exit_suffix) {
        (document.exit_portal, document.portal_appearance)
    } else {
        (
            document
                .forms
                .iter()
                .find(|form| form.callback == key)?
                .portal,
            document.portal_appearance,
        )
    };
    Some(NativeBinding {
        position,
        ordinal: DATA.ordinal,
        appearance,
        raw_destination: None,
    })
}

pub fn disguises() -> Vec<super::item_disguises::Rule> {
    let Ok(document) = document() else {
        return Vec::new();
    };
    document
        .forms
        .iter()
        .map(|form| super::item_disguises::Rule {
            key: form.condition.clone(),
            sources: document.sources.clone(),
            item: format!("oteryn:item.tibia.i{}", document.item),
            appearance: form.appearance,
            costume_duration_ms: None,
            track: form.stage.clone(),
            required: 0,
            requires: vec![super::reward_callbacks::TrackRequirement {
                track: form.previous.clone(),
                minimum: 1,
                maximum: 1,
            }],
            activation: Some(document.central),
            restore: None,
            use_text: DATA
                .disguise_message
                .replace("{}", &form.slug.replace('-', " ")),
            restore_text: String::new(),
            use_effect: DATA.use_effect,
            speech_type: DATA.speech_type,
        })
        .collect()
}

/// All form journal state uses canonical s2..s9 directly. No parallel phase counter.
/// Install existing-owner tracks before world_callbacks::extend.
/// Settlement and the NPC reward use canonical s10..s12.
pub fn extend(catalogue: super::QuestStateCatalogue) -> Result<super::QuestStateCatalogue, String> {
    let mut tracks = catalogue.tracks.clone();
    for (key, maximum) in (DATA.first_stage..=DATA.last_stage).map(|number| (stage(number), 1)) {
        if let Some(existing) = tracks.get(&key) {
            if existing.quest != QUEST
                || existing.initial != 0
                || existing.min != 0
                || existing.max != maximum
            {
                return Err(format!("Last Creep track ownership differs: {key}"));
            }
        } else {
            tracks.insert(
                key.clone(),
                super::QuestTrack {
                    key,
                    quest: QUEST.into(),
                    initial: 0,
                    min: 0,
                    max: maximum,
                },
            );
        }
    }
    super::QuestStateCatalogue::new(
        catalogue.content_revision,
        tracks.into_values().collect(),
        catalogue.transitions.into_values().collect(),
    )
    .map_err(|e| format!("{e:?}"))
}

/// Additive reward bindings must admit characters pinned before competitive settlement.
pub(super) fn retain_predecessor(catalogue: &mut super::QuestStateCatalogue) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let mut tracks = catalogue.tracks.clone();
    let mut transitions = catalogue.transitions.clone();
    for stage_number in DATA.claim_stage..=DATA.last_stage {
        tracks.remove(&stage(stage_number));
    }
    for callback in super::reward_callbacks::load()?
        .iter()
        .filter(|row| row.key.starts_with(REWARD_PREFIX))
    {
        transitions.remove(&callback.key);
        transitions.remove(&super::reward_callbacks::reward_rule_key(callback)?);
    }
    let claim = callbacks()?
        .into_iter()
        .find(|row| row.key == CLAIM)
        .ok_or("Last Creep claim")?;
    let claim_bytes = serde_json::to_vec(&claim).map_err(|error| error.to_string())?;
    let digest: String = Sha256::digest(claim_bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    transitions.remove(CLAIM);
    transitions.remove(&format!("oteryn:quest-world-plan/{digest}"));
    let hash = super::definition_hash(QUEST, &tracks, &transitions);
    catalogue
        .predecessors
        .entry(QUEST.into())
        .or_default()
        .push(super::NpcDefinitionPredecessor {
            hash,
            defaults: Default::default(),
        });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn competitive_trial_admits_casper_and_winner_bindings() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("q115-test")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::super::reward_callbacks::offered_for(lowered.catalogue())?;
        for key in ["intake", "report", "open-box"] {
            assert!(
                callbacks
                    .iter()
                    .any(|callback| callback.key == format!("{REWARD_PREFIX}{key}"))
            );
        }
        assert!(lowered.catalogue().transition(CLAIM).is_some());
        for callback in super::callbacks()? {
            assert_eq!(callback.requires_live_premium(), callback.key == START);
        }
        Ok(())
    }

    #[test]
    fn competitive_trial_round_admits_only_during_play_and_clips_to_event_end() {
        let start = 100;
        let second = start + TRIAL.period_seconds;
        let end = second + 60;
        assert_eq!(TRIAL.round(start - 1, start, end), None);
        assert_eq!(TRIAL.round(start + TRIAL.play_seconds, start, end), None);
        assert_eq!(
            TRIAL.round(second, start, end),
            Some(Round {
                starts: second,
                closes: end
            })
        );
        assert_eq!(TRIAL.round(end, start, end), None);
    }

    #[test]
    fn m23_last_creep_disguise_gates_require_player_steps_and_teleports() -> Result<(), String> {
        let callbacks = callbacks()?;
        let portal = callbacks
            .iter()
            .find(|callback| callback.effects.requires_item_disguise.is_some())
            .ok_or("matching portal")?;
        let mut use_gate = portal.clone();
        use_gate.trigger = Trigger::Use;
        let mut no_landing = portal.clone();
        no_landing.teleport = None;
        let mut monster_gate = portal.clone();
        monster_gate.actor_kind = super::super::world_callbacks::ActorKind::Monster;
        let mut empty_condition = portal.clone();
        empty_condition
            .effects
            .requires_item_disguise
            .as_mut()
            .ok_or("condition gate")?
            .condition
            .clear();
        for invalid in [use_gate, no_landing, monster_gate, empty_condition] {
            assert!(super::super::world_callbacks::validate_callbacks(&[invalid]).is_err());
        }
        let exit = callbacks
            .iter()
            .find(|callback| callback.effects.restore_disguise)
            .ok_or("restoration exit")?;
        let mut use_exit = exit.clone();
        use_exit.trigger = Trigger::Use;
        let mut no_exit_landing = exit.clone();
        no_exit_landing.teleport = None;
        for invalid in [use_exit, no_exit_landing] {
            assert!(super::super::world_callbacks::validate_callbacks(&[invalid]).is_err());
        }
        Ok(())
    }

    #[test]
    fn m23_last_creep_uses_fixed_forms_and_bare_exact_step_bindings() -> Result<(), String> {
        let descriptor = document()?;
        let callbacks = callbacks()?;
        assert_eq!(callbacks.len(), 12);
        assert_eq!(disguises().len(), 8);
        for callback in &callbacks {
            let binding = native_binding(&callback.key).ok_or("missing native binding")?;
            assert_eq!(binding.raw_destination, None);
            let selector = callback.selector.native.as_ref().ok_or("native selector")?;
            assert_eq!(
                (selector.position, selector.ordinal, selector.appearance),
                (binding.position, 1, binding.appearance)
            );
            assert!(
                callback.selector.position.is_none()
                    && callback.selector.unique.is_none()
                    && callback.selector.action.is_none()
                    && callback.selector.appearance.is_none()
            );
        }
        for form in &descriptor.forms {
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == form.callback)
                .ok_or("form")?;
            let required = callback
                .effects
                .requires_item_disguise
                .as_ref()
                .ok_or("condition gate")?;
            assert_eq!(
                required.item,
                format!("oteryn:item.tibia.i{}", form.appearance)
            );
            assert_eq!(required.condition, form.condition);
            assert_eq!(callback.teleport, Some(descriptor.safe));
        }
        let start = callbacks
            .iter()
            .find(|callback| callback.key == START)
            .ok_or("start")?;
        assert!(
            start.storage.iter().any(|state| state.track == stage(1)
                && state.preserve
                && (state.minimum, state.maximum) == (1, 1)),
            "M23 must not manufacture Casper TALK progress"
        );
        assert!(
            callbacks
                .iter()
                .filter(|callback| callback.key != CLAIM)
                .flat_map(|callback| &callback.storage)
                .all(|state| ![stage(10), stage(11), stage(12)].contains(&state.track))
        );
        Ok(())
    }
}
