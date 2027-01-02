//! Kesar's final siege report, Crystal 201189f data-global/npc/kesar_the_younger_day.lua:157,241-255.
//! Siege dialogue preserves the existing source mission and clock tracks.
use super::{QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTransition};

super::const_facts::facts!(include_str!("../../../../../content/quests/hero-of-bounac.json"),
    npc: Key,
    quest: Key,
    mission: Key,
    door: Key,
    start: Key,
    plan: Key,
    escort: Key,
    timer: Key,
    falcon: Key,
    cobra: Key,
    cobra_source: Key,
    complete: Key,
    achievement: Key,
    keyword: Key,
    reply: [Key; 7],
    siege: [(i64,i64); 3],
    report: i64,
    open_door: i64,
    delay_seconds: i64,
);

pub const NPC: &str = DATA.npc;
pub const QUEST: &str = DATA.quest;
pub const MISSION: &str = DATA.mission;
pub const DOOR: &str = DATA.door;
pub const START: &str = DATA.start;
pub const PLAN: &str = DATA.plan;
pub const ESCORT: &str = DATA.escort;
pub const TIMER: &str = DATA.timer;
pub const FALCON: &str = DATA.falcon;
pub const COBRA: &str = DATA.cobra;
pub const COBRA_SOURCE: &str = DATA.cobra_source;
pub const COMPLETE: &str = DATA.complete;
pub const ACHIEVEMENT: &str = DATA.achievement;

pub fn is_report(message: &str) -> bool {
    super::classic_talk::contains(message, DATA.keyword)
}

pub fn reply() -> Vec<String> {
    DATA.reply.into_iter().map(str::to_owned).collect()
}

pub(super) fn transition() -> QuestTransition {
    QuestTransition {
        world_change: None,
        key: COMPLETE.into(),
        quest: QUEST.into(),
        effects: vec![
            QuestEffect {
                track: MISSION.into(),
                from: QuestComparison::Ge(DATA.report),
                effect: QuestEffectKind::Set(DATA.report),
            },
            QuestEffect {
                track: DOOR.into(),
                from: QuestComparison::Any,
                effect: QuestEffectKind::Set(DATA.open_door),
            },
        ],
        completes: true,
        experience: None,
    }
}

pub(super) fn siege_transitions() -> [QuestTransition; 3] {
    std::array::from_fn(|i| {
        let key = [START, PLAN, ESCORT][i];
        let (from, to) = DATA.siege[i];
        let mut effects = vec![QuestEffect {
            track: MISSION.into(),
            from: QuestComparison::Eq(from),
            effect: QuestEffectKind::Set(to),
        }];
        if key != ESCORT {
            effects.push(QuestEffect {
                track: TIMER.into(),
                from: if key == PLAN {
                    QuestComparison::ElapsedAtLeast(DATA.delay_seconds)
                } else {
                    QuestComparison::Any
                },
                effect: QuestEffectKind::SetNow,
            });
        }
        QuestTransition {
            world_change: None,
            key: key.into(),
            quest: QUEST.into(),
            effects,
            completes: false,
            experience: None,
        }
    })
}

pub(super) fn extend(catalogue: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    for key in [MISSION, DOOR, TIMER] {
        if catalogue
            .track(key)
            .is_none_or(|track| track.quest != QUEST)
        {
            return Err(format!("Kesar source track {key}"));
        }
    }
    let mut transitions: Vec<_> = catalogue.transitions.values().cloned().collect();
    transitions.extend(siege_transitions());
    transitions.push(transition());
    QuestStateCatalogue::new(
        catalogue.content_revision,
        catalogue.tracks.into_values().collect(),
        transitions,
    )
    .map_err(|error| format!("{error:?}"))
}
