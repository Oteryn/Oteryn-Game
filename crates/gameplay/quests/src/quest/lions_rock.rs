//! Crystal 201189f actions_lions_rock.lua:13-79. Shared pagodas, personal trials.
use super::mechanic_tables::{self, Key, leaked};
use super::world_callbacks::{
    Callback, ItemOnTarget, NativeSelector, Passage, Position, Selector, Storage,
};
use super::{QuestRefusal, QuestStateCatalogue, QuestTrack};
use serde::Deserialize;

crate::quest::const_profile::profile! { "lions-rock.json";
    pub QUEST: &'static str = quest: text,
    pub QUESTLINE: &'static str = questline: text,
    pub(super) FOUNTAIN_CLOCK: &'static str = fountain_clock: text,
    pub(super) FOUNTAIN_TRANSITIONS: [&'static str; 2] = fountain_transitions: text[2],
    PAGODA: u16 = pagoda: word,
    LIT_PAGODA: u16 = lit_pagoda: word,
    OFFERING_COUNT: u16 = offering_count: word,
}
/// One trial: its flag, the offering at a statue and the pagoda that it lights.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Trial {
    #[serde(deserialize_with = "leaked")]
    pub(super) key: Key,
    #[serde(deserialize_with = "leaked")]
    pub(super) flag: Key,
    position: Position,
    ordinal: u8,
    appearance: u16,
    pagoda: Position,
    #[serde(deserialize_with = "leaked")]
    pub(super) item: Key,
    #[serde(deserialize_with = "leaked")]
    message: Key,
}

fn trials() -> &'static [Trial] {
    &mechanic_tables::get().lion_trials
}

/// The questline and the flag of a trial; every number past the last trial means the last.
pub(super) fn tracks(trial: u8) -> Vec<&'static str> {
    let trials = trials();
    trials
        .get(usize::from(trial))
        .or(trials.last())
        .map(|trial| vec![QUESTLINE, trial.flag])
        .unwrap_or_default()
}

pub fn binding(key: &str) -> Option<usize> {
    trials().iter().position(|trial| trial.key == key)
}

pub(crate) fn callbacks() -> Vec<Callback> {
    trials().iter().enumerate().map(|(index, trial)| {
        let Trial { position, ordinal, appearance, pagoda, .. } = *trial;
        let mut callback = super::source_world_objects::uneasy_crystal();
        callback.key = trial.key.into();
        callback.quest = QUEST.into();
        callback.selector = Selector { target_definition: None,
        position_aliases: Vec::new(),
        ordinal: None,
            native: Some(NativeSelector { position,ordinal,appearance }),
            position: Some(position), unique:None,action:None,appearance:Some(appearance),
        };
        callback.effects = Default::default();
        callback.native_rule = Some(super::native_rules::NativeRule::LionTrial { trial:index as u8 });
        callback.storage = [QUESTLINE, trial.flag].into_iter().enumerate().map(|(i,track)| Storage {
        set_if: None,
        add: None,
        read_only: false,
            track:track.into(),minimum:0,maximum:if i==0 {i64::from(i32::MAX)-1} else {0},
            set:0,preserve:true,increment:false,at_least:false,
        }).collect();
        callback.passages = vec![Passage {require_state: false, position:pagoda,appearance:PAGODA,replacement:Some(LIT_PAGODA),replacement_passable: None,create_on_close:None,if_present:false}];
        callback.item_on_target = Some(ItemOnTarget { source_fluid_subtype: None, on_step: false,item:trial.item.into(),alternatives:vec![],count:OFFERING_COUNT,replacement:None,target_replacement:None,target_remove:false,reusable:false,selected_instance:false,ingredients:vec![]});
        callback.success_message = Some(trial.message.into());
        callback.sources = vec!["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/lions_rock/actions_lions_rock.lua:13-79".into()];
        callback
    }).collect()
}

pub(crate) fn extend(catalogue: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    let mut tracks = catalogue.tracks.clone();
    for key in trials().iter().map(|trial| trial.flag) {
        tracks.insert(
            key.into(),
            QuestTrack {
                key: key.into(),
                quest: QUEST.into(),
                initial: 0,
                min: 0,
                max: 1,
            },
        );
    }
    QuestStateCatalogue::new(
        catalogue.content_revision,
        tracks.into_values().collect(),
        catalogue.transitions.into_values().collect(),
    )
    .map_err(|e| format!("{e:?}"))
}

pub fn apply(questline: i64, flag: i64) -> Result<[i64; 2], QuestRefusal> {
    if flag != 0 {
        return Err(QuestRefusal::StageMismatch);
    }
    let next = questline
        .max(1)
        .checked_add(1)
        .filter(|next| *next <= i64::from(i32::MAX))
        .ok_or(QuestRefusal::OutOfRange)?;
    Ok([next, 1])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lion_trial_preserves_source_counter_and_once_only_flags() {
        assert_eq!(apply(0, 0), Ok([2, 1]));
        assert_eq!(apply(1, 0), Ok([2, 1]));
        assert_eq!(apply(2, 0), Ok([3, 1]));
        assert_eq!(apply(3, 0), Ok([4, 1]));
        assert_eq!(apply(4, 1), Err(QuestRefusal::StageMismatch));
        assert_eq!(apply(i64::from(i32::MAX), 0), Err(QuestRefusal::OutOfRange));
    }
    #[test]
    fn lion_trials_are_closed_native_item_and_pagoda_bindings() -> Result<(), String> {
        for callback in callbacks() {
            super::super::world_callbacks::validate_callbacks(std::slice::from_ref(&callback))?;
            let mut wrong = callback.clone();
            wrong.item_on_target.as_mut().ok_or("input")?.item = "oteryn:item.tibia.i3595".into();
            assert!(super::super::world_callbacks::validate_callbacks(&[wrong]).is_err());
            let mut wrong = callback;
            wrong.passages[0].position.x += 1;
            assert!(super::super::world_callbacks::validate_callbacks(&[wrong]).is_err());
        }
        Ok(())
    }
}
