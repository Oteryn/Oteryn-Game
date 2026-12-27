//! Closed source bindings and committed feedback for native world rules.
use super::{Callback, NativeRule, Position, Trigger};
use crate::quest::{QuestTrackChange, cults_of_tibia as cults, unnatural_selection as dance};

crate::quest::const_profile::profile! { "native.json";
    STATUE_PREFIX: &'static str = statue_prefix: text,
    SONG_PREFIX: &'static str = song_prefix: text,
    NEST_PREFIX: &'static str = nest_prefix: text,
    NEST_PROGRESS: &'static str = nest_progress: text,
    SONG_WAIT: i64 = song_wait: number,
    NEST_BEFORE: i64 = nest_before: number,
    NEST_AFTER: i64 = nest_after: number,
    SYMBOL_ACTION: u16 = symbol_action: word,
    SYMBOL_LIMIT: i64 = symbol_limit: number,
    SYMBOL_TARGET: i64 = symbol_target: number,
    MISSION_LIMIT: i64 = mission_limit: number,
    QUESTLINE_LIMIT: i64 = questline_limit: number,
    WATER_EFFECT_POSITION: Position = water_effect_position: position,
    WATER_EFFECT: u16 = water_effect: word,
}

pub(super) fn valid_native_callback(callback: &Callback, rule: NativeRule) -> bool {
    if let NativeRule::LionTrial { trial } = rule {
        return super::super::lions_rock::callbacks().get(usize::from(trial)) == Some(callback);
    }
    let (trigger, position, action, ranges, source): (_, _, _, &[(i64, i64)], _) = match rule {
        NativeRule::SoulWarRemorse | NativeRule::SoulWarEnergy => return false,
        NativeRule::IceSealPaint { seal } => {
            return crate::quest::ice_islands_seals::callbacks::admitted(callback, seal);
        }
        NativeRule::CitadelCrystals { interaction } => return interaction.accepts(callback),
        NativeRule::MakeBelieveGong { interaction } => return interaction.accepts(callback),
        NativeRule::LionTrial { .. } => return false,
        NativeRule::BarbarianMead => (
            Trigger::Use,
            crate::quest::barbarian_mead::NATIVE.position,
            None,
            &crate::quest::barbarian_mead::RANGES,
            crate::quest::barbarian_mead::SOURCE,
        ),
        NativeRule::SeaSerpentTelescope => (
            Trigger::Use,
            crate::quest::sea_serpent::TELESCOPE.position,
            None,
            &crate::quest::sea_serpent::RANGES,
            crate::quest::sea_serpent::SOURCE,
        ),
        NativeRule::CultsSymbol { symbol } => {
            let Some(position) = cults::SYMBOL_POSITIONS.get(usize::from(symbol)).copied() else {
                return false;
            };
            (
                Trigger::Use,
                Position {
                    x: position.0,
                    y: position.1,
                    floor: position.2,
                },
                Some(SYMBOL_ACTION),
                &[
                    (0, SYMBOL_LIMIT),
                    (0, i64::from(i32::MAX)),
                    (0, i64::from(i32::MAX)),
                ],
                "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/cults_of_tibia/actions_cult_symbol.lua:",
            )
        }
        NativeRule::UnnaturalDance { tile } => {
            let Some(position) = tile
                .checked_sub(1)
                .and_then(|index| dance::TILES.get(usize::from(index)))
                .copied()
            else {
                return false;
            };
            // The nine positions are literal source config entries. StepIn observes
            // entry into the tile; it never guesses an absent UID or modifies map data.
            (
                Trigger::StepIn,
                Position {
                    x: position.0,
                    y: position.1,
                    floor: position.2,
                },
                None,
                &[
                    (1, dance::SEQUENCE.len() as i64),
                    (-1, MISSION_LIMIT),
                    (-1, QUESTLINE_LIMIT),
                ],
                "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/unnatural_selection/movements_mission3_dance_dance_evolution.lua:",
            )
        }
    };
    // The map file holds no action for a symbol, so its row may name the object there as well.
    let symbol_object = matches!(rule, NativeRule::CultsSymbol { .. })
        && callback.selector.native.as_ref().is_some_and(|object| {
            Some(&object.position) == callback.selector.position.as_ref() && object.appearance != 0
        });
    callback.quest == rule.quest()
        && callback.selector.native
            == match rule {
                NativeRule::BarbarianMead => Some(crate::quest::barbarian_mead::NATIVE),
                NativeRule::SeaSerpentTelescope => Some(crate::quest::sea_serpent::TELESCOPE),
                NativeRule::CultsSymbol { .. } if symbol_object => callback.selector.native.clone(),
                _ => None,
            }
        && callback.trigger == trigger
        && callback.selector.position
            == (rule != NativeRule::SeaSerpentTelescope).then_some(position)
        && callback.selector.position_aliases.is_empty()
        && callback.selector.action == action
        && callback.selector.ordinal.is_none()
        && callback.selector.unique.is_none()
        && callback.selector.appearance.is_none()
        && callback.storage.len() == rule.tracks().len()
        && rule
            .tracks()
            .iter()
            .copied()
            .zip(ranges.iter().copied())
            .all(|(track, (minimum, maximum))| {
                callback
                    .storage
                    .iter()
                    .filter(|storage| {
                        storage.track == track
                            && storage.preserve
                            && storage.minimum == minimum
                            && storage.maximum == maximum
                    })
                    .count()
                    == 1
            })
        && callback
            .sources
            .iter()
            .any(|reference| reference.starts_with(source))
        && !callback.completes
        && callback.requirements.is_none()
        && callback.admission.is_none()
        && callback.effects.outfit_reward.is_none()
        && callback.lever.is_none()
        && !callback.reversible
        && callback.passages.is_empty()
        && callback.teleport.is_none()
        && callback.facing.is_none()
        && callback.effects.is_empty()
        && !callback.completes
        && !callback.premium_required
        && callback.minimum_level.is_none()
        && callback.experience.is_none()
        && callback.monk_reward.is_none()
        && callback.present.is_empty()
        && callback.required_travel.is_empty()
        && callback.offerings.is_empty()
        && callback.item_on_target.is_none()
        && !callback.return_on_failure
        && callback.failure_message.is_none()
        && callback.success_message.is_none()
        && callback.effects == Default::default()
}

impl Callback {
    /// A native outcome may project a single source-authored effect from its receipt.
    pub fn committed_effect(&self, changes: &[QuestTrackChange]) -> Option<super::CallbackEffect> {
        if self.native_rule == Some(NativeRule::SeaSerpentTelescope)
            && changes.iter().any(|change| {
                change.track == crate::quest::sea_serpent::TRACKS[4] && change.after > change.before
            })
        {
            // Crystal actions_bait.lua:73, CONST_ME_WATERCREATURE.
            return Some(super::CallbackEffect {
                position: WATER_EFFECT_POSITION,
                effect: WATER_EFFECT,
            });
        }
        None
    }

    /// Presentation follows a newly committed receipt. Replayed receipts do not
    /// repeat success text; the dispatch owner supplies that distinction.
    pub fn committed_message<'a>(&'a self, changes: &[QuestTrackChange]) -> Option<&'a str> {
        if let Some(clock) = &self.effects.item_reward_cooldown
            && !self.world_reward_due(changes)
        {
            return Some(&clock.empty_message);
        }
        if self.key.starts_with(STATUE_PREFIX)
            && changes
                .iter()
                .any(|change| change.track.starts_with(SONG_PREFIX) && change.after == SONG_WAIT)
        {
            return Some("Return later. The statue has nothing to say yet.");
        }
        match self.native_rule {
            Some(NativeRule::SeaSerpentTelescope) => crate::quest::sea_serpent::message(changes),
            Some(NativeRule::BarbarianMead) => crate::quest::barbarian_mead::message(changes),
            // Crystal actions_cult_symbol.lua:43-47. Mission-only repair is silent.
            Some(NativeRule::CultsSymbol { .. }) => {
                let count = changes
                    .iter()
                    .find(|change| change.track == cults::OBJECTS)?;
                if count.after <= count.before {
                    return None;
                }
                if count.after < SYMBOL_TARGET {
                    Some(
                        "Your body reacts to this strange green substance as you reach out to touch it. You feel an urge for more of this energy.",
                    )
                } else if count.after == SYMBOL_TARGET {
                    Some(
                        "You gathered an impressive amount of power from simply touching the strange green symbols of the Barkless. But how...?",
                    )
                } else {
                    None
                }
            }
            // Crystal movements_mission3_dance_dance_evolution.lua:33-60.
            Some(NativeRule::UnnaturalDance { .. }) => {
                let step = changes
                    .iter()
                    .find(|change| change.track == dance::DANCE_STATUS_TRACK)?;
                if step.after == 1 {
                    Some("You did it wrong. now you have to start again.")
                } else if (step.before, step.after) == (1, 2) {
                    Some("Dance for the mighty Krunus!")
                } else if (step.before, step.after)
                    == (
                        dance::SEQUENCE.len() as i64,
                        dance::SEQUENCE.len() as i64 + 1,
                    )
                {
                    Some("Krunus should be pleased.")
                } else {
                    None
                }
            }
            Some(NativeRule::IceSealPaint { .. } | NativeRule::CitadelCrystals { .. }) => None,
            Some(NativeRule::MakeBelieveGong { interaction }) => interaction.message(changes),
            Some(NativeRule::SoulWarRemorse | NativeRule::SoulWarEnergy) => None,
            None if self.key.starts_with(NEST_PREFIX)
                && changes.iter().any(|change| {
                    change.track == NEST_PROGRESS
                        && (change.before, change.after) == (NEST_BEFORE, NEST_AFTER)
                }) =>
            {
                Some("You have destroyed a monster nest. Report back to Gnombold.")
            }
            Some(NativeRule::LionTrial { .. }) | None => self.success_message.as_deref(),
        }
    }
}
