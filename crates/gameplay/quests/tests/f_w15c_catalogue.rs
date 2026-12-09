use oteryn_gameplay_quests::quest::grizzly_adams::{
    self as grizzly, GrizzlyAction as Action, GrizzlyActor, GrizzlyRefusal, GrizzlyState,
    GrizzlyTransition,
};

// Crystal 201189f8 data-global/lib/quests/killing_in_the_name_of.lua:214-905.
// Task id, inclusive level bounds, kills, points, XP, repeat limit.
// Zero encodes a missing reward or an unlimited repeat count.
const TASKS: [(u8, u32, u32, i64, i64, i64, u8); 42] = [
    (1, 6, 49, 300, 1, 800, 3),
    (2, 6, 49, 300, 1, 500, 3),
    (3, 6, 49, 300, 2, 1500, 3),
    (4, 6, 49, 150, 3, 2500, 3),
    (5, 6, 49, 200, 3, 2000, 3),
    (6, 6, 49, 300, 3, 4000, 3),
    (7, 6, 49, 300, 2, 1000, 3),
    (8, 6, 49, 300, 2, 1000, 3),
    (9, 6, 49, 300, 2, 1000, 3),
    (10, 6, 49, 300, 2, 1500, 3),
    (11, 6, 49, 300, 0, 1500, 3),
    (12, 50, 79, 300, 2, 12000, 3),
    (13, 50, 79, 400, 2, 10000, 3),
    (14, 50, 79, 400, 2, 10000, 3),
    (15, 50, 79, 250, 2, 15000, 3),
    (16, 50, 79, 300, 2, 12000, 3),
    (17, 50, 79, 300, 2, 8000, 3),
    (18, 50, 79, 400, 3, 12000, 3),
    (19, 50, 79, 250, 2, 10000, 3),
    (20, 50, 79, 300, 2, 12000, 3),
    (21, 50, 79, 300, 3, 15000, 3),
    (22, 50, 79, 300, 2, 12000, 3),
    (23, 80, 129, 600, 3, 15000, 3),
    (24, 80, 129, 500, 3, 20000, 3),
    (25, 80, 129, 300, 4, 30000, 3),
    (26, 80, 129, 400, 3, 25000, 3),
    (27, 80, 129, 600, 0, 25000, 3),
    (28, 80, 129, 800, 3, 30000, 3),
    (29, 80, 129, 600, 3, 20000, 3),
    (30, 80, 129, 500, 3, 15000, 3),
    (31, 80, 129, 400, 2, 20000, 3),
    (32, 130, 9999, 650, 3, 30000, 0),
    (33, 130, 9999, 800, 4, 30000, 0),
    (34, 130, 9999, 500, 5, 40000, 0),
    (35, 130, 9999, 700, 4, 30000, 0),
    (36, 130, 9999, 900, 4, 30000, 0),
    (37, 130, 9999, 250, 5, 40000, 0),
    (38, 130, 9999, 500, 5, 30000, 0),
    (39, 130, 9999, 900, 3, 30000, 0),
    (40, 130, 9999, 650, 4, 30000, 0),
    (41, 130, 9999, 400, 6, 50000, 0),
    (42, 130, 9999, 6666, 0, 0, 1),
];

fn actor(level: u32) -> GrizzlyActor {
    GrizzlyActor {
        level,
        premium: true,
        level_after_reward: Some(level),
    }
}

fn state(entries: &[(u32, i64)]) -> GrizzlyState {
    entries
        .iter()
        .map(|&(id, value)| (grizzly::storage_track(id), value))
        .collect()
}

fn change(transition: &GrizzlyTransition, storage: u32) -> Option<i64> {
    let track = grizzly::storage_track(storage);
    transition
        .changes
        .iter()
        .find(|entry| entry.track == track)
        .map(|entry| entry.after)
}

#[test]
fn grizzly_task_catalogue_and_transition_rewards_match_crystal() -> Result<(), String> {
    let catalogue = grizzly::catalogue().map_err(|error| format!("{error:?}"))?;
    assert_eq!(catalogue.tasks.len(), TASKS.len());
    for (id, min, max, kills, points, xp, repeats) in TASKS {
        let action = Action::CompleteTask(id);
        let task = grizzly::task(id).ok_or("missing donor task")?;
        let task_id = u32::from(id);
        let task_slot = grizzly::QUEST_STORAGE_BASE + task_id;
        let kill_slot = grizzly::KILL_COUNTER_BASE + task_id;
        let repeat_slot = grizzly::REPEAT_STORAGE_BASE + task_id;
        assert_eq!(task.required, kills, "task {id}");
        assert_eq!(
            (task.minimum_level, task.maximum_level),
            (min, max),
            "task {id}"
        );
        assert_eq!(
            task.repeat_limit,
            (repeats != 0).then_some(repeats),
            "task {id}"
        );
        // At 71 points a level-130 character has no catch-up bonus, and below 50
        // a character at zero points has room for the entire base reward.
        let starting_points = if id == 42 {
            100
        } else if min >= 130 {
            71
        } else {
            0
        };
        let mut tracks = state(&[
            (grizzly::JOIN_STORAGE, 1),
            (grizzly::QUEST_LOG_STORAGE, 0),
            (grizzly::POINTS_STORAGE, starting_points),
        ]);
        for level in [min, max] {
            assert_eq!(
                grizzly::plan_action(&tracks, actor(level), &Action::StartTask(id)).map(|_| ()),
                Ok(()),
                "task {id} at {level}"
            );
        }
        for level in [min - 1, max + 1] {
            assert_eq!(
                grizzly::plan_action(&tracks, actor(level), &Action::StartTask(id)),
                Err(GrizzlyRefusal::Level),
                "task {id} at {level}"
            );
        }
        tracks.insert(grizzly::storage_track(repeat_slot), i64::from(repeats));
        // Crystal NPC:515-527 uses the ordinary repeat counter only for limited tasks.
        // The unlimited tasks still admit another run after each completion.
        if repeats != 0 {
            let start = grizzly::plan_action(&tracks, actor(min), &Action::StartTask(id));
            assert_eq!(
                start,
                Err(GrizzlyRefusal::RepeatLimit),
                "task {id} at its repeat limit"
            );
        }
        tracks.insert(grizzly::storage_track(repeat_slot), 0);
        tracks.insert(grizzly::storage_track(task_slot), 1);
        tracks.insert(grizzly::storage_track(kill_slot), kills - 1);
        assert_eq!(
            grizzly::plan_action(&tracks, actor(min), &action),
            Err(GrizzlyRefusal::KillsIncomplete),
            "task {id}"
        );
        tracks.insert(grizzly::storage_track(kill_slot), kills);
        let reward = grizzly::plan_action(&tracks, actor(min), &action)
            .map_err(|error| format!("task {id}: {error:?}"))?;
        assert_eq!(reward.experience, (xp != 0).then_some(xp), "task {id}");
        assert_eq!(
            change(&reward, grizzly::POINTS_STORAGE),
            (points != 0).then_some(starting_points + points),
            "task {id}"
        );
        assert_eq!(
            change(&reward, repeat_slot),
            Some(i64::from(repeats != 0)),
            "task {id}"
        );
    }

    // Crystal grizzly_adams.lua:485-504, 741-774. One point below the cap
    // permits the full award, and the level-130 catch-up steps are inclusive.
    for (level, current, expected) in [
        (49, 39, 4),
        (49, 40, 0),
        (50, 40, 4),
        (79, 69, 4),
        (79, 70, 0),
        (80, 70, 4),
        (129, 99, 4),
        (129, 100, 0),
        (130, 100, 4),
        (130, 20, 7),
        (130, 21, 6),
        (130, 40, 6),
        (130, 41, 5),
        (130, 70, 5),
        (130, 71, 4),
    ] {
        assert_eq!(
            grizzly::points_reward(level, current, 4),
            expected,
            "level {level}, points {current}"
        );
    }
    for (previous, level, points, promoted) in [
        (-1, 6, 10, 0),
        (0, 6, 20, 2),
        (2, 50, 40, 4),
        (4, 80, 70, 6),
        (6, 130, 100, 7),
    ] {
        let mut tracks = state(&[
            (grizzly::PROMOTION_STORAGE, previous),
            (grizzly::POINTS_STORAGE, points),
        ]);
        assert_eq!(grizzly::promotion_due(&tracks, level), Some(promoted));
        assert_eq!(grizzly::promotion_due(&tracks, level - 1), None);
        tracks.insert(grizzly::storage_track(grizzly::POINTS_STORAGE), points - 1);
        assert_eq!(grizzly::promotion_due(&tracks, level), None);
    }

    // Crystal grizzly_adams.lua:346-365, 776-819. Each regular boss has a paid
    // repeat visit. The first outgrown visit is free for the first three bands.
    for id in 1..=28 {
        let (level, free_level) = match id {
            1..=4 => (6, Some(50)),
            5..=9 => (50, Some(80)),
            10..=18 => (80, Some(130)),
            _ => (130, None),
        };
        let boss = grizzly::boss(id).ok_or("missing donor boss")?;
        let mut tracks = state(&[(grizzly::BOSS_POINTS_STORAGE, 2)]);
        let choose = Action::SelectBoss(id);
        let select = |tracks: &GrizzlyState, level| {
            grizzly::plan_action(tracks, actor(level), &choose)
                .map_err(|error| format!("boss {id}: {error:?}"))
        };
        let paid = select(&tracks, level)?;
        assert_eq!(change(&paid, grizzly::BOSS_POINTS_STORAGE), Some(1));
        assert_eq!(change(&paid, boss.storage), Some(1));
        if let Some(free_level) = free_level {
            assert_eq!(
                change(
                    &select(&tracks, free_level - 1)?,
                    grizzly::BOSS_POINTS_STORAGE
                ),
                Some(1)
            );
            assert_eq!(
                change(&select(&tracks, free_level)?, grizzly::BOSS_POINTS_STORAGE),
                None
            );
        }
        tracks.insert(grizzly::storage_track(boss.storage), 3);
        assert_eq!(
            change(
                &select(&tracks, free_level.unwrap_or(level))?,
                grizzly::BOSS_POINTS_STORAGE
            ),
            Some(1)
        );
    }
    Ok(())
}
