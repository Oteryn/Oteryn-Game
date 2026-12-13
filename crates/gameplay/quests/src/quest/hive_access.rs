//! Hive Born's personal scent permit uses the existing QuestState timestamp owner.
//! Wiki56902@930222:20 (c8dd90a99df4f596c9db4b3231b19e9d3c1ad70b306d37f9e4b37d90fb207d0b):
//! fifty Favour Points buy seven days. Eastern access is stage2, western stage3.
//! Gate positions/appearances and outer-route stairs are native B3. Per-floor west/east
//! gate families and entry sides are explicit native choices, not donor Lua conditions.
//! In particular, floor5's western gate has x33534: a global x threshold is incorrect.
//! Outward crossings remain available after the personal scent or World stage expires.
//! Crystal hive_gates.lua:3-24 SHA4bb33cb5df62c5619cea16effdc571f1765e60065866813c6228ab273218834b
//! supplies the per-appearance axis and opposite-side destination.
use super::world_callbacks::{Callback, Position, Selector, Trigger};
pub const FAVOUR: &str = "oteryn:quest-progress/hive/favour";
pub const PURCHASED: &str = "oteryn:quest-progress/hive/scent-purchased-at";
pub const BUY: &str = "oteryn:quest-transition/hive-native-scent-purchase";
pub const DURATION_SECONDS: i64 = 7 * 24 * 60 * 60;
pub const fn favour_reward(task: u8) -> i64 {
    if task < 4 { 1 } else { 2 }
}
pub fn permit_valid(purchased: i64, now: i64) -> bool {
    purchased > 0
        && now >= purchased
        && i128::from(now) - i128::from(purchased) < i128::from(DURATION_SECONDS)
}
/// BR 45931@401315: each claim checks the lifetime total without spending it.
pub const INSECTOID_QUEST: &str = "oteryn:quest.authored.insectoid_outfits_quest";
pub const COSTUME_ROOM_STAGE: u8 = 3;
const COSTUME_CLAIMS: &str = "oteryn:quest-progress/hive/insectoid-claims";

pub(super) fn costume_journal() -> super::log::QuestLogQuest {
    use super::log::{JournalText, QuestJournal, QuestLogKind, QuestLogMission, QuestLogQuest};

    QuestLogQuest {
        key: INSECTOID_QUEST.into(),
        title: "Insectoid Outfits Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((COSTUME_CLAIMS.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Western Hive Costume Room".into(),
            track: COSTUME_CLAIMS.into(),
            start_value: 1,
            end_value: 3,
            journal: QuestJournal::PerStage(
                [
                    (1, "You earned the Insectoid outfit. Return with an active scent and 500 total War Experience for the first addon."),
                    (2, "You earned the first addon. Return with an active scent and 1,000 total War Experience for the second addon."),
                    (3, "You earned both Insectoid addons and Bane of the Hive."),
                ]
                .into_iter()
                .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    }
}

pub fn costume_claim_requirement(key: &str) -> Option<i64> {
    match key {
        "oteryn:quest-callback/hive-insectoid-claim-0" => Some(300),
        "oteryn:quest-callback/hive-insectoid-claim-1" => Some(500),
        "oteryn:quest-callback/hive-insectoid-claim-2" => Some(1000),
        _ => None,
    }
}

/// Each committed Orockle turn-in awards as much War Experience as Favour.
/// The receipt survives both scent purchases and World occurrence changes.
pub fn war_experience_sources() -> impl Iterator<Item = (&'static str, i64)> {
    use super::shared_world_progress::{BINDINGS, SharedAction};
    BINDINGS.iter().filter_map(|binding| match binding.action {
        SharedAction::HiveTask(task) => Some((binding.key, favour_reward(task))),
        _ => None,
    })
}

#[derive(Clone, Copy, Debug)]
pub struct Gate {
    pub appearance: u16,
    pub position: Position,
    pub minimum_stage: u8,
    pub outer_route: Position,
}
pub const GATES: [Gate; 48] = [
    Gate {
        appearance: 13290,
        position: Position {
            x: 33495,
            y: 31197,
            floor: -1,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33501,
            y: 31197,
            floor: -1,
        },
    },
    Gate {
        appearance: 13291,
        position: Position {
            x: 33495,
            y: 31198,
            floor: -1,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33501,
            y: 31197,
            floor: -1,
        },
    },
    Gate {
        appearance: 13292,
        position: Position {
            x: 33495,
            y: 31199,
            floor: -1,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33501,
            y: 31197,
            floor: -1,
        },
    },
    Gate {
        appearance: 13290,
        position: Position {
            x: 33598,
            y: 31227,
            floor: -1,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33577,
            y: 31235,
            floor: -1,
        },
    },
    Gate {
        appearance: 13291,
        position: Position {
            x: 33598,
            y: 31228,
            floor: -1,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33577,
            y: 31235,
            floor: -1,
        },
    },
    Gate {
        appearance: 13292,
        position: Position {
            x: 33598,
            y: 31229,
            floor: -1,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33577,
            y: 31235,
            floor: -1,
        },
    },
    Gate {
        appearance: 13290,
        position: Position {
            x: 33491,
            y: 31192,
            floor: -2,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33501,
            y: 31197,
            floor: -2,
        },
    },
    Gate {
        appearance: 13291,
        position: Position {
            x: 33491,
            y: 31193,
            floor: -2,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33501,
            y: 31197,
            floor: -2,
        },
    },
    Gate {
        appearance: 13292,
        position: Position {
            x: 33491,
            y: 31194,
            floor: -2,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33501,
            y: 31197,
            floor: -2,
        },
    },
    Gate {
        appearance: 13290,
        position: Position {
            x: 33577,
            y: 31220,
            floor: -2,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33606,
            y: 31229,
            floor: -2,
        },
    },
    Gate {
        appearance: 13291,
        position: Position {
            x: 33577,
            y: 31221,
            floor: -2,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33606,
            y: 31229,
            floor: -2,
        },
    },
    Gate {
        appearance: 13292,
        position: Position {
            x: 33577,
            y: 31222,
            floor: -2,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33606,
            y: 31229,
            floor: -2,
        },
    },
    Gate {
        appearance: 13290,
        position: Position {
            x: 33492,
            y: 31198,
            floor: -3,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33519,
            y: 31206,
            floor: -3,
        },
    },
    Gate {
        appearance: 13291,
        position: Position {
            x: 33492,
            y: 31199,
            floor: -3,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33519,
            y: 31206,
            floor: -3,
        },
    },
    Gate {
        appearance: 13292,
        position: Position {
            x: 33492,
            y: 31200,
            floor: -3,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33519,
            y: 31206,
            floor: -3,
        },
    },
    Gate {
        appearance: 13278,
        position: Position {
            x: 33563,
            y: 31225,
            floor: -3,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33580,
            y: 31231,
            floor: -3,
        },
    },
    Gate {
        appearance: 13279,
        position: Position {
            x: 33564,
            y: 31225,
            floor: -3,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33580,
            y: 31231,
            floor: -3,
        },
    },
    Gate {
        appearance: 13280,
        position: Position {
            x: 33565,
            y: 31225,
            floor: -3,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33580,
            y: 31231,
            floor: -3,
        },
    },
    Gate {
        appearance: 13290,
        position: Position {
            x: 33492,
            y: 31200,
            floor: -4,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33519,
            y: 31206,
            floor: -4,
        },
    },
    Gate {
        appearance: 13291,
        position: Position {
            x: 33492,
            y: 31201,
            floor: -4,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33519,
            y: 31206,
            floor: -4,
        },
    },
    Gate {
        appearance: 13292,
        position: Position {
            x: 33492,
            y: 31202,
            floor: -4,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33519,
            y: 31206,
            floor: -4,
        },
    },
    Gate {
        appearance: 13278,
        position: Position {
            x: 33582,
            y: 31220,
            floor: -4,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33580,
            y: 31231,
            floor: -4,
        },
    },
    Gate {
        appearance: 13279,
        position: Position {
            x: 33583,
            y: 31220,
            floor: -4,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33580,
            y: 31231,
            floor: -4,
        },
    },
    Gate {
        appearance: 13280,
        position: Position {
            x: 33584,
            y: 31220,
            floor: -4,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33580,
            y: 31231,
            floor: -4,
        },
    },
    Gate {
        appearance: 13290,
        position: Position {
            x: 33534,
            y: 31204,
            floor: -5,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33518,
            y: 31193,
            floor: -5,
        },
    },
    Gate {
        appearance: 13291,
        position: Position {
            x: 33534,
            y: 31205,
            floor: -5,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33518,
            y: 31193,
            floor: -5,
        },
    },
    Gate {
        appearance: 13292,
        position: Position {
            x: 33534,
            y: 31206,
            floor: -5,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33518,
            y: 31193,
            floor: -5,
        },
    },
    Gate {
        appearance: 13290,
        position: Position {
            x: 33599,
            y: 31226,
            floor: -5,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33594,
            y: 31230,
            floor: -5,
        },
    },
    Gate {
        appearance: 13291,
        position: Position {
            x: 33599,
            y: 31227,
            floor: -5,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33594,
            y: 31230,
            floor: -5,
        },
    },
    Gate {
        appearance: 13292,
        position: Position {
            x: 33599,
            y: 31228,
            floor: -5,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33594,
            y: 31230,
            floor: -5,
        },
    },
    Gate {
        appearance: 13278,
        position: Position {
            x: 33513,
            y: 31183,
            floor: -6,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33519,
            y: 31209,
            floor: -6,
        },
    },
    Gate {
        appearance: 13279,
        position: Position {
            x: 33514,
            y: 31183,
            floor: -6,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33519,
            y: 31209,
            floor: -6,
        },
    },
    Gate {
        appearance: 13280,
        position: Position {
            x: 33515,
            y: 31183,
            floor: -6,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33519,
            y: 31209,
            floor: -6,
        },
    },
    Gate {
        appearance: 13278,
        position: Position {
            x: 33562,
            y: 31228,
            floor: -6,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33594,
            y: 31230,
            floor: -6,
        },
    },
    Gate {
        appearance: 13279,
        position: Position {
            x: 33563,
            y: 31228,
            floor: -6,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33594,
            y: 31230,
            floor: -6,
        },
    },
    Gate {
        appearance: 13280,
        position: Position {
            x: 33564,
            y: 31228,
            floor: -6,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33594,
            y: 31230,
            floor: -6,
        },
    },
    Gate {
        appearance: 13290,
        position: Position {
            x: 33484,
            y: 31204,
            floor: -7,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33480,
            y: 31203,
            floor: -7,
        },
    },
    Gate {
        appearance: 13291,
        position: Position {
            x: 33484,
            y: 31205,
            floor: -7,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33480,
            y: 31203,
            floor: -7,
        },
    },
    Gate {
        appearance: 13292,
        position: Position {
            x: 33484,
            y: 31206,
            floor: -7,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33480,
            y: 31203,
            floor: -7,
        },
    },
    Gate {
        appearance: 13278,
        position: Position {
            x: 33588,
            y: 31238,
            floor: -7,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33590,
            y: 31268,
            floor: -7,
        },
    },
    Gate {
        appearance: 13279,
        position: Position {
            x: 33589,
            y: 31238,
            floor: -7,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33590,
            y: 31268,
            floor: -7,
        },
    },
    Gate {
        appearance: 13280,
        position: Position {
            x: 33590,
            y: 31238,
            floor: -7,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33590,
            y: 31268,
            floor: -7,
        },
    },
    Gate {
        appearance: 13278,
        position: Position {
            x: 33505,
            y: 31209,
            floor: -8,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33484,
            y: 31314,
            floor: -8,
        },
    },
    Gate {
        appearance: 13279,
        position: Position {
            x: 33506,
            y: 31209,
            floor: -8,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33484,
            y: 31314,
            floor: -8,
        },
    },
    Gate {
        appearance: 13280,
        position: Position {
            x: 33507,
            y: 31209,
            floor: -8,
        },
        minimum_stage: 3,
        outer_route: Position {
            x: 33484,
            y: 31314,
            floor: -8,
        },
    },
    Gate {
        appearance: 13290,
        position: Position {
            x: 33539,
            y: 31198,
            floor: -8,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33587,
            y: 31261,
            floor: -8,
        },
    },
    Gate {
        appearance: 13291,
        position: Position {
            x: 33539,
            y: 31199,
            floor: -8,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33587,
            y: 31261,
            floor: -8,
        },
    },
    Gate {
        appearance: 13292,
        position: Position {
            x: 33539,
            y: 31200,
            floor: -8,
        },
        minimum_stage: 2,
        outer_route: Position {
            x: 33587,
            y: 31261,
            floor: -8,
        },
    },
];
pub fn gate_key(index: usize) -> String {
    format!("oteryn:quest-callback/hive-native-gate-{index}")
}
pub fn gate(key: &str) -> Option<&'static Gate> {
    let index = key
        .strip_prefix("oteryn:quest-callback/hive-native-gate-")?
        .parse::<usize>()
        .ok()?;
    GATES.get(index).filter(|_| key == gate_key(index))
}

/// Inner journal checkpoints observe the same stage and scent as their gates.
pub fn checkpoint_stage(key: &str) -> Option<u8> {
    match key {
        "oteryn:quest-callback/worldchg-m31/hive_born/eastern-inner" => Some(2),
        "oteryn:quest-callback/worldchg-m31/hive_born/western-inner" => Some(3),
        _ => None,
    }
}
/// The frozen actor is on the inner side; crossing moves toward the bound outer route.
pub fn is_egress(key: &str, actor: Position) -> bool {
    let Some(gate) = gate(key) else {
        return false;
    };
    if actor.floor != gate.position.floor {
        return false;
    }
    let (source, barrier, outer) = if gate.appearance < 13290 {
        (actor.y, gate.position.y, gate.outer_route.y)
    } else {
        (actor.x, gate.position.x, gate.outer_route.x)
    };
    (outer > barrier && source < barrier) || (outer < barrier && source > barrier)
}
/// This key is derived only by the server from its frozen actor snapshot. It is not
/// registered as a callback selector and never replaces the original source/CAS key.
pub fn observation_key(key: &str, actor: Position) -> String {
    if is_egress(key, actor) {
        format!("{key}/exit")
    } else {
        key.into()
    }
}
pub fn exit_gate(key: &str) -> Option<&'static Gate> {
    gate(key.strip_suffix("/exit")?)
}

pub fn destination(key: &str, actor: Position) -> Option<Position> {
    let gate = gate(key)?;
    if actor.floor != gate.position.floor {
        return None;
    }
    let mut target = gate.position;
    if (13278..=13283).contains(&gate.appearance) {
        if actor.y == target.y {
            return None;
        }
        target.y = if actor.y > target.y {
            target.y.checked_sub(1)?
        } else {
            target.y.checked_add(1)?
        };
    } else {
        if actor.x == target.x {
            return None;
        }
        target.x = if actor.x > target.x {
            target.x.checked_sub(1)?
        } else {
            target.x.checked_add(1)?
        };
    }
    Some(target)
}
pub fn callbacks() -> Vec<Callback> {
    GATES.iter().enumerate().map(|(index,gate)|Callback {
        step_requirements: None,
        use_range: 1,
        disguise: None,
        state_operations: Vec::new(),
        completes: false,
        premium_required: false,
        present: Vec::new(),
        required_travel: Vec::new(),
        failure_teleport: None, track_initials: Default::default(), required_completed_quests: Vec::new(), admission: None, requires_premium: false,actor_kind: Default::default(), opening_only: false, requires_world_admission: false, facing: None, state_ops: Vec::new(), world_requirements: Vec::new(),
        key:gate_key(index),quest:super::shared_world_progress::HIVE_QUEST.into(),trigger:Trigger::Use,
        selector:Selector { target_definition: None,
        position_aliases: Vec::new(),
        ordinal: None,native: None,position:Some(gate.position),unique:None,action:None,appearance:Some(gate.appearance)},
        lever:None,reversible:false,passages:vec![],teleport:Some(gate.position),storage:vec![],minimum_level:None, character_requirements: None,
        experience: None, world_change: None,monk_reward:None,offerings:vec![],item_on_target:None,return_on_failure:false,
        failure_message:Some("The Hive rejects your scent.".into()),success_message:None,native_rule:None,effects:Default::default(),remote_teleport:None,item_reward:None,reward_bundle:false,achievements:vec![],activation:None,requirements:None,
        sources:vec!["crystalserver:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:data/scripts/actions/objects/hive_gates.lua:3-24; wiki56902@930222:20; native B3 exact gates, authored east/west membership".into()],
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hive_costume_room_claims_have_cumulative_thresholds_and_once_only_rewards()
    -> Result<(), String> {
        let callbacks = super::super::world_callbacks::load()?;
        let catalogue = super::super::loader::load_embedded_quest_state("hive-outfits")
            .map_err(|error| format!("{error:?}"))?;
        let claims: Vec<_> = callbacks
            .iter()
            .filter(|callback| callback.quest == INSECTOID_QUEST)
            .collect();
        assert_eq!(claims.len(), 3);
        for (index, (claim, threshold)) in claims.into_iter().zip([300, 500, 1000]).enumerate() {
            assert_eq!(costume_claim_requirement(&claim.key), Some(threshold));
            assert!(claim.requires_world_admission && claim.requires_live_premium());
            assert_eq!(claim.storage[0].track, COSTUME_CLAIMS);
            assert_eq!(claim.storage[0].minimum, index as i64);
            assert_eq!(claim.storage[0].maximum, index as i64);
            assert_eq!(claim.storage[0].set, index as i64 + 1);
            assert_eq!(claim.completes, index == 2);
            assert_eq!(claim.achievements.len(), usize::from(index == 2));
            assert_eq!(
                claim
                    .effects
                    .outfit_reward
                    .as_ref()
                    .ok_or("outfit reward")?
                    .addons,
                index as u8
            );
            let state = catalogue.catalogue();
            let transition = state.transition(&claim.key).ok_or("lowered claim")?;
            let before = std::collections::BTreeMap::from([(COSTUME_CLAIMS.into(), index as i64)]);
            let changes = state
                .evaluate(transition, &before, 0)
                .map_err(|error| format!("{error:?}"))?;
            assert_eq!(changes[0].after, index as i64 + 1);
            let after =
                std::collections::BTreeMap::from([(COSTUME_CLAIMS.into(), changes[0].after)]);
            assert_eq!(
                state.evaluate(transition, &after, 0),
                Err(super::super::QuestRefusal::StageMismatch)
            );
        }
        let log = super::super::log::loader::load_embedded_quest_log(&catalogue)?;
        assert!(
            log.content
                .active()
                .quests()
                .iter()
                .any(|quest| quest.key == INSECTOID_QUEST)
        );
        let sources: Vec<_> = war_experience_sources().map(|(_, points)| points).collect();
        assert_eq!(sources, [1, 1, 1, 1, 2, 2]);
        assert_eq!(costume_claim_requirement(&gate_key(0)), None);
        assert!(!permit_valid(100, 100 + DURATION_SECONDS));
        Ok(())
    }
}
