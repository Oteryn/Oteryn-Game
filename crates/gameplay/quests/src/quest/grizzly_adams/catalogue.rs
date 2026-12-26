use std::collections::BTreeSet;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Lines<'a> {
    points: &'a str,
    boss_points: &'a str,
    ask: &'a str,
    rank: &'a str,
    hunted: &'a str,
    required: &'a str,
    creature: &'a str,
    reported: &'a str,
    complete: &'a str,
    enter: &'a str,
    entered: &'a str,
    report: &'a str,
    defeated: &'a str,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded text is a build defect"
)]
static LINES: std::sync::LazyLock<Lines<'static>> = std::sync::LazyLock::new(|| {
    let source = include_str!("../../../../../../content/quests/grizzly-journal.json");
    assert!(source.trim_start().starts_with('{'));
    let lines: Lines = serde_json::from_str(source).expect("invalid grizzly-journal text");
    assert!(
        [
            lines.hunted,
            lines.required,
            lines.creature,
            lines.enter,
            lines.entered,
            lines.defeated
        ]
        .iter()
        .all(|line| line.contains("{}"))
    );
    assert_eq!(source.matches('{').count(), 7);
    assert_eq!(source.matches('}').count(), 7);
    lines
});

#[test]
fn embedded_grizzly_journal_loads() {
    std::sync::LazyLock::force(&LINES);
}

use super::*;
use crate::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack, QuestTransition,
};

/// Replace only Grizzly-owned track bounds and add contextual action declarations. The
/// old single-write source fragments cannot bypass the new compound rule evaluation.
pub fn extend(mut catalogue: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    let data = super::catalogue().map_err(|error| format!("{error:?}"))?;
    let owned: BTreeSet<_> = data.storages.iter().map(|row| row.key.as_str()).collect();
    for storage in &data.storages {
        if catalogue
            .tracks
            .get(&storage.key)
            .is_some_and(|track| track.quest != QUEST)
        {
            return Err(format!(
                "Grizzly storage has another owner: {}",
                storage.key
            ));
        }
        catalogue.tracks.insert(
            storage.key.clone(),
            QuestTrack {
                key: storage.key.clone(),
                quest: QUEST.into(),
                initial: -1,
                min: -1,
                max: i64::from(i32::MAX),
            },
        );
    }
    for (key, max) in campaign::TRACKS.into_iter().zip([11, 650, 1]) {
        catalogue.tracks.insert(
            key.into(),
            QuestTrack {
                key: key.into(),
                quest: QUEST.into(),
                initial: 0,
                min: 0,
                max,
            },
        );
    }
    for transition in catalogue.transitions.values_mut() {
        if transition.quest == QUEST
            && transition
                .effects
                .iter()
                .any(|effect| owned.contains(effect.track.as_str()))
        {
            for effect in &mut transition.effects {
                effect.effect = QuestEffectKind::Computed;
            }
        }
    }
    let mut actions = vec![
        GrizzlyAction::Join,
        GrizzlyAction::Promote,
        GrizzlyAction::StartSpecialTask,
    ];
    for task in &data.tasks {
        actions.extend([
            GrizzlyAction::StartTask(task.id),
            GrizzlyAction::CancelTask(task.id),
            GrizzlyAction::CompleteTask(task.id),
            GrizzlyAction::KillCreature {
                task_id: task.id,
                creature: String::new(),
                observed_revision: 1,
            },
        ]);
    }
    for boss in &data.bosses {
        actions.extend([
            GrizzlyAction::EnterBoss(boss.id),
            GrizzlyAction::BossKill {
                boss_id: boss.id,
                observed_revision: 1,
            },
        ]);
        if boss.task_id.is_some() {
            actions.extend([
                GrizzlyAction::SelectBoss(boss.id),
                GrizzlyAction::ReportBoss(boss.id),
            ]);
        }
    }
    for action in actions {
        let experience = match action {
            GrizzlyAction::CompleteTask(id) => task(id).and_then(|task| task.experience),
            _ => None,
        };
        let key = action.transition_key();
        if catalogue.transitions.contains_key(&key) {
            return Err(format!("duplicate Grizzly transition: {key}"));
        }
        catalogue
            .transitions
            .insert(key.clone(), marker(key, experience));
    }
    // The ordinary definition hash includes the source facts/rule version through this
    // refused marker key, and therefore survives every later catalogue extension.
    let digest: String = definition_hash()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let key = format!("{TRANSITION_PREFIX}rules-{digest}");
    catalogue.transitions.insert(key.clone(), marker(key, None));
    QuestStateCatalogue::new(
        catalogue.content_revision,
        catalogue.tracks.into_values().collect(),
        catalogue.transitions.into_values().collect(),
    )
    .map_err(|error| format!("{error:?}"))
}

fn marker(key: String, experience: Option<i64>) -> QuestTransition {
    QuestTransition {
        world_change: None,
        key,
        quest: QUEST.into(),
        completes: false,
        experience,
        effects: vec![QuestEffect {
            track: storage_track(JOIN_STORAGE),
            from: QuestComparison::Any,
            effect: QuestEffectKind::Computed,
        }],
    }
}

/// Native progress text for the existing Grizzly missions. Preserve the source mission
/// order/names and all other NPC missions; only the previously unbound Grizzly text changes.
#[must_use]
pub fn journal(
    name: &str,
    source_track: &str,
    start_value: i64,
    end_value: i64,
) -> Option<crate::quest::log::QuestLogMission> {
    use crate::quest::log::{
        JournalPiece as P, JournalText as T, QuestJournal as J, QuestLogMission,
    };
    if let Some(task) = super::regional_tasks::journal(name, source_track) {
        return Some(task);
    }
    let track = format!("oteryn:{}", source_track.split_once(':')?.1);
    let content = if track == storage_track(QUEST_LOG_STORAGE) {
        J::Fixed(T::Template(vec![
            P::Text(LINES.points.into()),
            P::Track(storage_track(POINTS_STORAGE)),
            P::Text(LINES.boss_points.into()),
            P::Track(storage_track(BOSS_POINTS_STORAGE)),
            P::Text(LINES.ask.into()),
        ]))
    } else if track == storage_track(PROMOTION_STORAGE) {
        J::Fixed(T::Text(LINES.rank.into()))
    } else if let Some(task) = super::catalogue()
        .ok()?
        .tasks
        .iter()
        .find(|task| track == storage_track(KILLS_STORAGE_BASE + u32::from(task.id)))
    {
        let mut pieces = vec![
            P::Text(LINES.hunted.replace("{}", &task.name)),
            P::TrackerCounter(storage_track(KILL_COUNTER_BASE + u32::from(task.id))),
            P::Text(LINES.required.replace("{}", &task.required.to_string())),
        ];
        for creature in &task.creatures {
            if let Some(storage) = creature.alt_storage {
                pieces.extend([
                    P::Text(LINES.creature.replace("{}", &creature.name)),
                    P::TrackerCounter(storage_track(storage)),
                ]);
            }
        }
        J::PerStage(BTreeMap::from([
            (0, T::Template(pieces)),
            (1, T::Text(LINES.reported.into())),
            (2, T::Text(LINES.complete.into())),
        ]))
    } else {
        let boss = super::catalogue()
            .ok()?
            .bosses
            .iter()
            .find(|boss| track == storage_track(boss.storage))?;
        J::PerStage(BTreeMap::from([
            (1, T::Text(LINES.enter.replace("{}", &boss.name))),
            (
                2,
                T::Template(vec![
                    P::Text(LINES.entered.replace("{}", &boss.name)),
                    P::Track(storage_track(boss.kill_storage)),
                    P::Text(LINES.report.into()),
                ]),
            ),
            (3, T::Text(LINES.defeated.replace("{}", &boss.name))),
        ]))
    };
    Some(QuestLogMission {
        name: name.into(),
        track,
        start_value,
        end_value,
        journal: content,
    })
}
