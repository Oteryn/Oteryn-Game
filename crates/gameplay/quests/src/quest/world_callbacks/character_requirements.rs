//! M03: chosen 25 Years recipe requires promotion and regular blessings.
//! Premium: content/quests/definitions/quests-00000-00099.json:1, record 89
//! (Pits of Inferno chosen recipe requirements).
//! Evidence: content/quests/definitions/quests-00200-00299.json:1 (record 67,
//! requirements); donor actions_time_machine.lua:26-35 supplies the world trigger,
//! not these owner-selected prerequisites.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CharacterRequirements {
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub premium: bool,
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub promoted: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blessings: Vec<String>,
    /// A currently equipped native Item in the Extra slot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equipped_extra: Option<String>,
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub diving_helmet: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_any: Option<StepAny>,
    /// Accepted native item appearances in the currently equipped head slot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equipped_head_any_of: Option<Vec<u16>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outfit_addon: Option<OutfitAddonRequirement>,
}

/// Check ownership for the character's durable sex using the active outfit catalogue.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct OutfitAddonRequirement {
    pub outfit: String,
    pub addon: u8,
    pub owned: bool,
}

impl OutfitAddonRequirement {
    fn valid(&self) -> bool {
        (1..=2).contains(&self.addon)
            && self.outfit.len() <= 128
            && self
                .outfit
                .strip_prefix("oteryn:outfit.")
                .is_some_and(|stem| {
                    !stem.is_empty()
                        && stem.bytes().all(|byte| {
                            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'
                        })
                })
    }
}

/// A read-only StepIn gate. Either current fact is sufficient for passage.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StepAny {
    pub carried_items: Vec<String>,
    pub active_condition: ActiveCondition,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ActiveCondition {
    Invisible,
}

impl StepAny {
    pub fn allows(&self, carries_item: bool, condition_active: bool) -> bool {
        carries_item || condition_active
    }
}

impl super::Callback {
    pub fn step_any(&self) -> Option<&StepAny> {
        self.character_requirements.as_ref()?.step_any.as_ref()
    }
}

pub(super) fn step_any_admitted(callback: &super::Callback) -> bool {
    use super::{ActorKind, CallbackEffects, Trigger};
    callback.trigger == Trigger::StepIn
        && callback.actor_kind == ActorKind::Player
        && callback.return_on_failure
        && !callback.requires_world_admission
        && !callback.requires_durable_commit()
        && !callback.requires_live_premium()
        && callback.remote_teleport.is_none()
        && (callback.teleport.is_none() || callback.selector.native.is_some())
        && callback.lever.is_none()
        && callback.passages.is_empty()
        && callback.world_requirements.is_empty()
        && *callback.effects
            == CallbackEffects {
                teleport_effect: callback.effects.teleport_effect,
                ..Default::default()
            }
}

impl CharacterRequirements {
    pub(super) fn has_equipped_head(&self) -> bool {
        self.equipped_head_any_of.is_some()
    }

    pub(super) fn admits(&self, callback: &super::Callback) -> bool {
        if self.step_any.is_some() {
            return self.valid() && step_any_admitted(callback);
        }
        if self.outfit_addon.is_some() {
            let selector = &callback.selector;
            return self.valid()
                && callback.actor_kind == super::ActorKind::Player
                && callback.is_read_only()
                && callback.trigger == super::Trigger::Use
                && (selector.native.is_some()
                    || (selector.position.is_some()
                        && selector.ordinal.is_some()
                        && selector.action.is_some()
                        && selector.appearance.is_some()))
                && !self.has_equipped_head()
                && !self.premium
                && !self.promoted
                && self.blessings.is_empty();
        }
        self.valid()
            && callback.actor_kind == super::ActorKind::Player
            && if self.has_equipped_head() {
                callback.trigger == super::Trigger::StepIn
                    && callback.is_read_only()
                    && !callback.requires_world_admission
                    && !callback.reversible
                    && !self.premium
                    && !self.promoted
                    && self.blessings.is_empty()
            } else {
                callback.requires_world_admission
            }
    }

    pub(super) fn valid(&self) -> bool {
        if let Some(gate) = &self.step_any {
            return !self.premium
                && !self.promoted
                && self.blessings.is_empty()
                && self.equipped_head_any_of.is_none()
                && self.outfit_addon.is_none()
                && self.equipped_extra.is_none()
                && !self.diving_helmet
                && (1..=4).contains(&gate.carried_items.len())
                && gate.carried_items.iter().collect::<BTreeSet<_>>().len()
                    == gate.carried_items.len()
                && gate.carried_items.iter().all(|key| {
                    key.starts_with("oteryn:item.") && crate::quest::valid_quest_key(key)
                });
        }
        (self.premium
            || self.promoted
            || !self.blessings.is_empty()
            || self.has_equipped_head()
            || self.outfit_addon.is_some()
            || self.equipped_extra.is_some()
            || self.diving_helmet)
            && self.equipped_extra.as_ref().is_none_or(|item| {
                item.starts_with("oteryn:item.") && super::super::valid_quest_key(item)
            })
            && self
                .outfit_addon
                .as_ref()
                .is_none_or(OutfitAddonRequirement::valid)
            && self.equipped_head_any_of.as_ref().is_none_or(|items| {
                (1..=8).contains(&items.len())
                    && !items.contains(&0)
                    && items.iter().collect::<BTreeSet<_>>().len() == items.len()
            })
            && self.blessings.len() <= 8
            && self.blessings.iter().all(|key| {
                key.len() <= 128
                    && key.strip_prefix("oteryn:blessing.").is_some_and(|stem| {
                        !stem.is_empty()
                            && stem
                                .bytes()
                                .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
                    })
            })
            && self.blessings.iter().collect::<BTreeSet<_>>().len() == self.blessings.len()
    }
}

/// Both native Marapur vortices require a worn diver's helmet.
pub fn marapur_dive(callback: &super::Callback) -> bool {
    use super::{ActorKind, Position, StepInTransition, Trigger};
    let (x, y, appearance, to_x, to_y, scripted_teleport) = match callback.key.as_str() {
        "oteryn:quest-callback/authored-within-the-tides/reef-dive" => {
            (33743, 32778, 21739, 33742, 32775, false)
        }
        "oteryn:quest-callback/authored-within-the-tides/lovers-pearl-dive" => {
            (33884, 32741, 39725, 33884, 32740, true)
        }
        _ => return false,
    };
    let entrance = Position { x, y, floor: -7 };
    let destination = Position {
        x: to_x,
        y: to_y,
        floor: -8,
    };
    callback.quest == "oteryn:quest.within_the_tides_quest"
        && callback.trigger == Trigger::StepIn
        && callback.actor_kind == ActorKind::Player
        && callback.requires_world_admission
        && callback.return_on_failure
        && callback.selector.native.as_ref().is_some_and(|source| {
            (source.position, source.ordinal, source.appearance) == (entrance, 1, appearance)
        })
        && callback.teleport == Some(destination)
        && *callback.effects
            == super::CallbackEffects {
                scripted_teleport,
                step_in_transition: Some(StepInTransition::Teleport { destination }),
                ..Default::default()
            }
        && callback
            .character_requirements
            .as_ref()
            .is_some_and(|requirements| {
                requirements.diving_helmet
                    && !requirements.premium
                    && !requirements.promoted
                    && requirements.blessings.is_empty()
                    && requirements.equipped_extra.is_none()
            })
}

/// Closed chosen-entry profile; source provenance is not broadened to arbitrary URLs.
pub(super) fn entry_admitted(callback: &super::Callback) -> bool {
    use super::{ActorKind, Position, Trigger};
    let Some(requirements) = &callback.character_requirements else {
        return false;
    };
    let Some(native) = &callback.selector.native else {
        return false;
    };
    let (route, source, shape) = match callback.quest.as_str() {
        "oteryn:quest.25_years_of_tibia_quest" => {
            let Some(part) = (if callback.key == "oteryn:quest-callback/qm03/anniversary" {
                Some(5)
            } else {
                callback
                    .key
                    .strip_prefix("oteryn:quest-callback/qm03/anniversary-")
                    .and_then(|part| part.parse::<u16>().ok())
                    .and_then(|appearance| appearance.checked_sub(25091))
                    .filter(|part| *part < 9 && *part != 5)
            }) else {
                return false;
            };
            let regular = [
                "the_spiritual_shielding",
                "the_embrace_of_tibia",
                "the_fire_of_the_suns",
                "the_spark_of_the_phoenix",
                "the_wisdom_of_solitude",
            ];
            (
                "25_years_of_tibia_quest",
                "content/quests/definitions/quests-00200-00299.json#/records/67",
                callback.trigger == Trigger::Use
                    && callback.minimum_level == Some(20)
                    && requirements.promoted
                    && requirements.blessings.len() == 5
                    && regular.iter().all(|stem| {
                        requirements
                            .blessings
                            .contains(&format!("oteryn:blessing.{stem}"))
                    })
                    && native.position
                        == Position {
                            x: 32429 + part % 3,
                            y: 32164 + part / 3,
                            floor: -8,
                        }
                    && native.ordinal == 1
                    && native.appearance == 25091 + part
                    && callback.teleport
                        == Some(Position {
                            x: 33453,
                            y: 31030,
                            floor: -8,
                        }),
            )
        }
        "oteryn:quest.the_pits_of_inferno_quest" => (
            "the_pits_of_inferno_quest",
            "content/quests/definitions/quests-00000-00099.json#/records/89",
            callback.key == "oteryn:quest-callback/m03/pits-of-inferno-entry"
                && callback.trigger == Trigger::StepIn
                && callback.minimum_level == Some(80)
                && !requirements.promoted
                && requirements.blessings.is_empty()
                && native.position
                    == Position {
                        x: 32795,
                        y: 32335,
                        floor: -8,
                    }
                && native.ordinal == 0
                && native.appearance == 354
                && callback.teleport.is_none()
                && callback.sources.iter().any(|source| {
                    source == "https://www.tibiawiki.com.br/wiki/Pits_of_Inferno_Quest"
                }),
        ),
        _ => return false,
    };
    shape
        && requirements.premium
        && callback.requires_world_admission
        && callback.actor_kind == ActorKind::Player
        && callback.return_on_failure
        && callback.selector.position == Some(native.position)
        && callback.selector.appearance == Some(native.appearance)
        && callback.selector.unique.is_none()
        && callback.selector.action.is_none()
        && callback.lever.is_none()
        && !callback.reversible
        && !callback.opening_only
        && callback.passages.is_empty()
        && callback.offerings.is_empty()
        && callback.item_on_target.is_none()
        && callback.native_rule.is_none()
        && (callback.effects.is_empty()
            || (route == "25_years_of_tibia_quest"
                && callback.effects.iter().next().is_none()
                && *callback.effects
                    == super::CallbackEffects {
                        scripted_teleport: true,
                        ..Default::default()
                    }))
        && callback.operation_count() == 0
        && callback.experience.is_none()
        && callback.monk_reward.is_none()
        && callback.sources.iter().any(|entry| entry == source)
        && callback.storage.len() == 1
        && callback.storage.iter().all(|storage| {
            storage.track == format!("oteryn:quest-progress/chosen-source/{route}/s1")
                && storage.minimum == 0
                && storage.maximum == 1
                && storage.set == 1
                && storage.at_least
                && !storage.increment
                && !storage.preserve
        })
}

/// Chosen first-entry counters start at zero; legacy donor storage keeps -1.
pub(super) fn entry_initial(callback: &super::Callback, storage: &super::Storage) -> Option<i64> {
    (entry_admitted(callback) && callback.storage.first() == Some(storage)).then_some(0)
}

#[cfg(test)]
mod tests {
    use super::super::{load_for, validate_callbacks};
    use crate::quest::loader::load_embedded_quest_state;

    #[test]
    fn step_any_erayo_entry_is_registered() -> Result<(), String> {
        let callbacks = super::super::embedded_callbacks()?;
        let gate = callbacks
            .iter()
            .find(|callback| callback.key == "oteryn:quest-callback/assassin-erayo-house")
            .ok_or("Erayo entrance missing")?;
        assert_eq!(gate.trigger, super::super::Trigger::StepIn);
        assert!(gate.failure_teleport.is_some());
        let rule = gate
            .step_any()
            .ok_or("Erayo entrance requirements missing")?;
        for (item, condition, expected) in [
            (false, false, false),
            (true, false, true),
            (false, true, true),
            (true, true, true),
        ] {
            assert_eq!(rule.allows(item, condition), expected);
        }
        for (field, value) in [
            ("trigger", serde_json::json!("use")),
            ("return_on_failure", serde_json::json!(false)),
            ("requires_world_admission", serde_json::json!(true)),
        ] {
            let mut invalid = serde_json::to_value(gate).map_err(|err| err.to_string())?;
            invalid[field] = value;
            assert!(
                super::super::parse(
                    &serde_json::json!({"schema": 1, "callbacks": [invalid]}).to_string()
                )
                .is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn calassa_dive_is_a_read_only_equipped_head_step() -> Result<(), String> {
        let dive = super::super::load()?
            .into_iter()
            .find(|callback| callback.key == "oteryn:quest-callback/explorer-society-calassa-dive")
            .ok_or("missing Calassa dive")?;
        assert_eq!(dive.trigger, super::super::Trigger::StepIn);
        assert_eq!(dive.selector.action, Some(2070));
        assert_eq!(
            dive.character_requirements
                .as_ref()
                .and_then(|requirements| requirements.equipped_head_any_of.as_deref()),
            Some([5460, 11585, 13995].as_slice())
        );
        assert!(dive.return_on_failure);
        assert!(dive.is_read_only());
        assert!(!dive.requires_durable_commit());
        Ok(())
    }

    #[test]
    fn equipped_head_step_rejects_invalid_requirements_and_triggers() -> Result<(), String> {
        use serde_json::json;
        let dive = super::super::load()?
            .into_iter()
            .find(|callback| callback.has_equipped_head_requirement())
            .ok_or("missing equipped head callback")?;
        let original = serde_json::to_value(dive).map_err(|error| error.to_string())?;
        for items in [
            json!([]),
            json!([0]),
            json!([5460, 5460]),
            json!([1, 2, 3, 4, 5, 6, 7, 8, 9]),
        ] {
            let mut row = original.clone();
            row["character_requirements"]["equipped_head_any_of"] = items;
            assert!(
                super::super::parse(&json!({"schema": 1, "callbacks": [row]}).to_string()).is_err()
            );
        }
        for (field, value) in [
            ("trigger", json!("use")),
            ("return_on_failure", json!(false)),
        ] {
            let mut row = original.clone();
            row[field] = value;
            assert!(
                super::super::parse(&json!({"schema": 1, "callbacks": [row]}).to_string()).is_err()
            );
        }
        assert!(
            super::super::parse(&json!({"schema": 1, "callbacks": [original]}).to_string()).is_ok()
        );
        Ok(())
    }

    #[test]
    fn calassa_outfit_gate_is_read_only_and_source_bound() -> Result<(), String> {
        let state = load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = state.catalogue();
        let callback = load_for(catalogue)?
            .into_iter()
            .find(|callback| callback.key == "oteryn:quest-callback/calassa-comb-door")
            .ok_or("Calassa gate missing from the live registry")?;
        assert!(callback.opens_quest_door());
        assert_eq!(callback.teleport, callback.selector.position);
        let [gate] = callback.storage.as_slice() else {
            return Err("expected one stage guard".into());
        };
        let track = catalogue.track(&gate.track).ok_or("missing stage track")?;
        assert_eq!(track.quest, callback.quest);
        assert!(track.initial < gate.minimum && track.max > gate.maximum);
        let requirement = callback
            .character_requirements
            .as_ref()
            .and_then(|requirements| requirements.outfit_addon.as_ref())
            .ok_or("missing addon guard")?;
        assert!(!requirement.owned);
        for (addon, read_only, action) in [
            (0, true, callback.selector.action),
            (3, true, callback.selector.action),
            (1, false, callback.selector.action),
            (1, true, None),
        ] {
            let mut invalid = callback.clone();
            invalid.storage[0].read_only = read_only;
            invalid.selector.action = action;
            if let Some(requirement) = invalid
                .character_requirements
                .as_mut()
                .and_then(|requirements| requirements.outfit_addon.as_mut())
            {
                requirement.addon = addon;
            }
            assert!(validate_callbacks(&[invalid]).is_err());
        }
        Ok(())
    }
}
