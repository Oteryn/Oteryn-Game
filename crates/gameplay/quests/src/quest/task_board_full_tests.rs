use super::*;

fn creatures() -> Vec<TaskBoardCreature> {
    // Master draws only from its authored pool, so its rows use pool keys.
    let mut master = include_str!("../../../../../content/quests/weekly-master-creatures.txt")
        .lines()
        .filter(|line| !line.starts_with('#'));
    (0..48)
        .map_while(|i| {
            let stars = (i % 6) as u8;
            let race = if stars >= 4 {
                master.next()?.to_owned()
            } else {
                format!("oteryn:creature.taskboard_test_{i}")
            };
            Some(TaskBoardCreature {
                race,
                bestiary_stars: stars,
                experience: 100,
                preyable: true,
                prey_exclusive: false,
            })
        })
        .collect()
}

fn context(creatures: &[TaskBoardCreature]) -> TaskBoardContext<'_> {
    TaskBoardContext {
        level: 400,
        has_vocation: true,
        now_unix_seconds: 1_800_000_000,
        period: 42,
        reset_day: Some(42),
        creatures,
        reroll_tokens: 0,
    }
}

fn apply(
    data: &mut TaskBoardData,
    balances: &mut TaskBoardBalances,
    action: TaskBoardAction,
    context: &TaskBoardContext<'_>,
) -> Result<TaskBoardEffects, TaskBoardRefusal> {
    apply_action(data, balances, &action, context, &mut |_| 0)
}

#[test]
fn oldest_replacement_is_fifo_and_shares_the_daily_reset() -> Result<(), TaskBoardRefusal> {
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    let mut ctx = context(&[]);
    let replace = TaskBoardAction::ReplaceOldestBountyToken;
    for balance in [0, 9, 11] {
        ctx.reroll_tokens = balance;
        assert_eq!(
            apply(&mut data, &mut balances, replace.clone(), &ctx),
            Err(TaskBoardRefusal::WrongState)
        );
        assert_eq!(data, TaskBoardData::default());
    }
    ctx.reroll_tokens = 10;
    data.reroll_token_days = (1..=10).map(Some).collect();
    let effects = apply(&mut data, &mut balances, replace.clone(), &ctx)?;
    assert_eq!(
        (effects.reroll_tokens_spent, effects.reroll_tokens_granted),
        (1, 1)
    );
    assert_eq!(
        data.reroll_token_days,
        (2..=10).chain([42]).map(Some).collect::<Vec<_>>()
    );
    let once = data.clone();
    assert_eq!(
        apply(&mut data, &mut balances, replace.clone(), &ctx),
        Err(TaskBoardRefusal::Cooldown)
    );
    ctx.reroll_tokens = 9;
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::ClaimDailyBountyToken,
            &ctx
        ),
        Err(TaskBoardRefusal::Cooldown)
    );
    assert_eq!(data, once);
    ctx.reset_day = Some(43);
    ctx.reroll_tokens = 10;
    apply(&mut data, &mut balances, replace, &ctx)?;
    assert_eq!(
        data.reroll_token_days,
        (3..=10).chain([42, 43]).map(Some).collect::<Vec<_>>()
    );
    Ok(())
}

#[test]
fn task_board_tier_thresholds_match_reference() {
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    for (difficulty, minimum) in [(0, 1), (1, 30), (2, 150), (3, 400)] {
        for action in [
            TaskBoardAction::StartWeekly { difficulty },
            TaskBoardAction::ChangeBountyDifficulty { difficulty },
        ] {
            let mut data = TaskBoardData::default();
            let mut balances = TaskBoardBalances::default();
            ctx.level = minimum - 1;
            assert_eq!(
                apply_action(&mut data, &mut balances, &action, &ctx, &mut |_| 0),
                Err(TaskBoardRefusal::LevelTooLow),
                "{action:?} at level {}",
                ctx.level
            );
            assert_eq!(data, TaskBoardData::default());
            ctx.level = minimum;
            assert!(
                apply_action(&mut data, &mut balances, &action, &ctx, &mut |_| 0).is_ok(),
                "{action:?} at level {}",
                ctx.level
            );
        }
    }
}

#[test]
fn difficulty_counts_and_caps_match_crystal() -> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    for (difficulty, kills, any, cap) in [
        (0, 50, 1000, 200000),
        (1, 100, 2000, 800000),
        (2, 200, 3000, 3000000),
        (3, 300, 4000, 799999880000008),
    ] {
        let mut data = TaskBoardData::default();
        let mut balances = TaskBoardBalances::default();
        ctx.level = minimum_level(difficulty).ok_or(TaskBoardRefusal::InvalidInput)?;
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::StartWeekly { difficulty },
            &ctx,
        )?;
        let board = data.weekly.as_ref().ok_or(TaskBoardRefusal::WrongState)?;
        assert_eq!(board.kills.len(), 5);
        assert_eq!(board.deliveries.len(), 6);
        assert_eq!(board.any_required, any);
        assert!(board.kills.iter().all(|task| task.required == kills));
        assert_eq!(weekly_experience(20_000_000, difficulty)?, cap);
        let races: BTreeSet<_> = board.kills.iter().map(|task| &task.race).collect();
        let items: BTreeSet<_> = board.deliveries.iter().map(|task| task.item_id).collect();
        assert_eq!(races.len(), 5);
        assert_eq!(items.len(), 6);
        for task in &board.kills {
            let creature = catalogue
                .iter()
                .find(|creature| creature.race == task.race)
                .ok_or(TaskBoardRefusal::MissingCatalogue)?;
            assert!(stars_match(difficulty, creature.bestiary_stars, false));
        }
        assert_eq!(
            apply(
                &mut data,
                &mut balances,
                TaskBoardAction::StartWeekly { difficulty },
                &ctx
            ),
            Err(TaskBoardRefusal::WrongState)
        );
    }
    assert_eq!(minimum_level(4), None);
    assert_eq!(weekly_experience(8, 4), Err(TaskBoardRefusal::InvalidInput));
    Ok(())
}

#[test]
fn weekly_experience_uses_current_level_and_exact_rounding() -> Result<(), TaskBoardRefusal> {
    for (level, amount) in [
        (1, 50),
        (8, 1100),
        (10, 1850),
        (82, 162050),
        (83, 165503),
        (999, 1992014),
        (1000, 1994008),
        (2000, 7988008),
    ] {
        assert_eq!(weekly_experience(level, 3)?, amount, "level {level}");
    }
    assert_eq!(weekly_experience(1000, 0)?, 200_000);
    assert_eq!(weekly_experience(1000, 1)?, 800_000);
    assert_eq!(weekly_experience(2000, 2)?, 3_000_000);
    assert_eq!(weekly_experience(0, 0), Err(TaskBoardRefusal::InvalidInput));
    assert_eq!(
        weekly_experience(u32::MAX, 3),
        Err(TaskBoardRefusal::ArithmeticOverflow)
    );
    Ok(())
}

#[test]
fn completion_multiplier_uses_current_weekly_thresholds() -> Result<(), TaskBoardRefusal> {
    for (count, multiplier) in [
        (0, 1),
        (4, 2),
        (5, 2),
        (8, 3),
        (9, 3),
        (12, 5),
        (13, 5),
        (16, 8),
        (17, 8),
        (18, 8),
    ] {
        assert_eq!(completion_multiplier(count), multiplier);
    }
    let board = WeeklyBoard {
        period: 1,
        difficulty: 3,
        any_required: 4000,
        any_kills: 4000,
        kills: (0..8)
            .map(|i| WeeklyKillTask {
                content_generation: None,
                race: format!("race{i}"),
                required: 300,
                current: 300,
            })
            .collect(),
        deliveries: (0..9)
            .map(|_| WeeklyDeliveryTask {
                item_id: 811,
                required: 20,
                delivered: true,
            })
            .collect(),
        finished: false,
    };
    assert_eq!(board.rewards()?, (13_320, 18));
    let four_deliveries = WeeklyBoard {
        difficulty: 0,
        any_kills: 0,
        kills: Vec::new(),
        deliveries: board.deliveries.into_iter().take(4).collect(),
        ..board
    };
    assert_eq!(four_deliveries.rewards()?, (600, 4));
    Ok(())
}

/// Whoever skips the credit of an unwanted kill must lose nothing by it.
#[test]
fn a_kill_that_no_task_wants_changes_nothing() -> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    let start = TaskBoardAction::StartWeekly { difficulty: 0 };
    apply(&mut data, &mut balances, start, &ctx)?;
    let week = Some(ctx.period);
    let any = catalogue[0].race.clone();
    assert!(
        data.wanted_kills(week).contains(&any),
        "any creature counts"
    );

    let board = data.weekly.as_mut().ok_or(TaskBoardRefusal::WrongState)?;
    board.any_kills = board.any_required;
    board.kills[0].current = board.kills[0].required;
    let (done, open) = (board.kills[0].race.clone(), board.kills[1].race.clone());
    data.bounty.state = BountyStatus::Active;
    data.bounty.active = Some(BountyTask {
        content_generation: None,
        rarity_bonus_raised_grade: None,
        elite: false,
        dust: 0,
        race: "oteryn:creature.taskboard_bounty".to_owned(),
        required: 2,
        current: 1,
        experience: 0,
        points: 1,
        grade: 0,
        difficulty: 0,
        slot: 0,
    });
    let races = catalogue.iter().map(|creature| creature.race.as_str());
    let mut wanted = 0;
    for race in races.chain(["oteryn:creature.taskboard_bounty"]) {
        let credit = TaskBoardAction::CreditKill {
            race: race.to_owned(),
        };
        let (mut after, mut paid) = (data.clone(), balances.clone());
        let effects = apply(&mut after, &mut paid, credit, &ctx)?;
        let changed = after != data || paid != balances || effects.weekly_completions != 0;
        assert_eq!(data.wanted_kills(week).contains(race), changed, "{race}");
        wanted += u32::from(changed);
    }
    assert!(wanted >= 2, "a weekly task and the bounty");
    assert!(data.wanted_kills(week).contains(&open));
    assert!(!data.wanted_kills(week).contains(&done));

    for later in [Some(ctx.period + 7), None] {
        assert!(data.wanted_kills(later).contains(&done), "the week is paid");
    }
    data.bounty.state = BountyStatus::Completed;
    data.weekly
        .as_mut()
        .ok_or(TaskBoardRefusal::WrongState)?
        .finished = true;
    assert_eq!(data.wanted_kills(week), WantedKills::default());
    Ok(())
}

#[test]
fn all_weekly_tasks_progress_together_and_xp_is_immediate_once() -> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    ctx.level = 10;
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::StartWeekly { difficulty: 0 },
        &ctx,
    )?;
    let board = data.weekly.as_mut().ok_or(TaskBoardRefusal::WrongState)?;
    board.any_kills = board.any_required - 1;
    board.kills[0].current = board.kills[0].required - 1;
    let race = board.kills[0].race.clone();
    let effects = apply(
        &mut data,
        &mut balances,
        TaskBoardAction::CreditKill { race: race.clone() },
        &ctx,
    )?;
    assert_eq!(effects.experience, 3_700);
    assert_eq!(
        effects.weekly_completions, 2,
        "the progression owner must plan any, then specific, using the level after each award"
    );
    assert_eq!((balances.points, balances.soulseals), (0, 0));
    let repeated = apply(
        &mut data,
        &mut balances,
        TaskBoardAction::CreditKill { race },
        &ctx,
    )?;
    assert_eq!((repeated.experience, repeated.weekly_completions), (0, 0));
    ctx.level = 83;
    let board = data.weekly.as_mut().ok_or(TaskBoardRefusal::WrongState)?;
    board.kills[1].current = board.kills[1].required - 1;
    let race = board.kills[1].race.clone();
    let specific = apply(
        &mut data,
        &mut balances,
        TaskBoardAction::CreditKill { race },
        &ctx,
    )?;
    assert_eq!(
        (specific.experience, specific.weekly_completions),
        (165_503, 1)
    );
    let board = data.weekly.as_ref().ok_or(TaskBoardRefusal::WrongState)?;
    assert_eq!(board.completed_kills(), 3);
    Ok(())
}

#[test]
fn delivery_requests_exact_custody_debit_and_cannot_repeat() -> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::Deliver { slot: 0 },
            &ctx
        ),
        Err(TaskBoardRefusal::WrongState)
    );
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::StartWeekly { difficulty: 0 },
        &ctx,
    )?;
    let task = data
        .weekly
        .as_ref()
        .ok_or(TaskBoardRefusal::WrongState)?
        .deliveries[0]
        .clone();
    let effects = apply(
        &mut data,
        &mut balances,
        TaskBoardAction::Deliver { slot: 0 },
        &ctx,
    )?;
    assert_eq!(
        effects.consume_items,
        vec![TaskBoardItemQuantity {
            item_id: task.item_id,
            amount: task.required
        }]
    );
    assert_eq!(effects.experience, 200_000);
    assert_eq!(effects.weekly_completions, 1);
    assert_eq!(balances.points, 0);
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::Deliver { slot: 0 },
            &ctx
        ),
        Err(TaskBoardRefusal::WrongState)
    );
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::Deliver { slot: 9 },
            &ctx
        ),
        Err(TaskBoardRefusal::InvalidInput)
    );
    Ok(())
}

#[test]
fn only_server_save_period_settles_points_and_soulseals_once() -> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::StartWeekly { difficulty: 0 },
        &ctx,
    )?;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::Deliver { slot: 0 },
        &ctx,
    )?;
    ctx.now_unix_seconds += 100 * 86_400;
    apply(&mut data, &mut balances, TaskBoardAction::Query, &ctx)?;
    assert_eq!(
        (balances.points, balances.soulseals),
        (0, 0),
        "node/database wall-time is not the reset authority"
    );
    ctx.period += 1;
    apply(&mut data, &mut balances, TaskBoardAction::Query, &ctx)?;
    assert_eq!((balances.points, balances.soulseals), (75, 1));
    apply(&mut data, &mut balances, TaskBoardAction::Query, &ctx)?;
    assert_eq!((balances.points, balances.soulseals), (75, 1));
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::Deliver { slot: 1 },
            &ctx
        ),
        Err(TaskBoardRefusal::WrongState)
    );
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::StartWeekly { difficulty: 1 },
        &ctx,
    )?;
    assert_eq!(
        data.weekly
            .as_ref()
            .ok_or(TaskBoardRefusal::WrongState)?
            .period,
        ctx.period
    );
    ctx.period -= 1;
    assert_eq!(
        apply(&mut data, &mut balances, TaskBoardAction::Query, &ctx),
        Err(TaskBoardRefusal::WrongState)
    );
    Ok(())
}

#[test]
fn second_weekly_start_preserves_progress_and_accrued_rewards_until_reset()
-> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    ctx.level = 400;
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::StartWeekly { difficulty: 0 },
        &ctx,
    )?;
    let board = data.weekly.as_mut().ok_or(TaskBoardRefusal::WrongState)?;
    board.any_kills = 17;
    board.kills[0].current = board.kills[0].required - 1;
    let race = board.kills[0].race.clone();
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::CreditKill { race },
            &ctx
        )?
        .weekly_completions,
        1
    );
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::Deliver { slot: 0 },
        &ctx,
    )?;
    let before = data.clone();
    let funds = balances.clone();
    assert_eq!(
        before
            .weekly
            .as_ref()
            .ok_or(TaskBoardRefusal::WrongState)?
            .rewards()?,
        (100, 2)
    );
    let mut draws = 0;
    let refused = apply_action(
        &mut data,
        &mut balances,
        &TaskBoardAction::StartWeekly { difficulty: 3 },
        &ctx,
        &mut |_| {
            draws += 1;
            0
        },
    );
    assert_eq!(refused, Err(TaskBoardRefusal::WrongState));
    assert_eq!(
        draws, 0,
        "an active-board refusal must not generate replacement tasks"
    );
    assert_eq!(data, before);
    assert_eq!(balances, funds);
    ctx.period += 1;
    apply(&mut data, &mut balances, TaskBoardAction::Query, &ctx)?;
    assert_eq!((balances.points, balances.soulseals), (100, 2));
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::StartWeekly { difficulty: 3 },
        &ctx,
    )?;
    let next = data.weekly.as_ref().ok_or(TaskBoardRefusal::WrongState)?;
    assert_eq!(
        (
            next.period,
            next.difficulty,
            next.any_kills,
            next.rewards()?
        ),
        (ctx.period, 3, 0, (0, 0))
    );
    Ok(())
}

#[test]
fn expansion_entitlement_adds_three_slots_and_survives_the_reset() -> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::StartWeekly { difficulty: 2 },
        &ctx,
    )?;
    let first = data
        .weekly
        .as_ref()
        .ok_or(TaskBoardRefusal::WrongState)?
        .kills
        .clone();
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::GrantExpansion,
        &ctx,
    )?;
    let board = data.weekly.as_ref().ok_or(TaskBoardRefusal::WrongState)?;
    assert_eq!((board.kills.len() + 1, board.deliveries.len()), (9, 9));
    assert_eq!(&board.kills[..5], first.as_slice());
    assert!(data.expansion);
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::GrantExpansion,
            &ctx
        ),
        Err(TaskBoardRefusal::AlreadyPurchased)
    );
    ctx.period += 1;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::StartWeekly { difficulty: 0 },
        &ctx,
    )?;
    assert_eq!(
        data.weekly
            .as_ref()
            .ok_or(TaskBoardRefusal::WrongState)?
            .kills
            .len(),
        8
    );
    assert_eq!(
        SHOP_OFFERS.len(),
        24,
        "commented 50000-point expansion is not an active offer"
    );
    assert!(stars_match(2, 2, true) && stars_match(2, 5, true));
    assert!(!stars_match(2, 2, false) && !stars_match(2, 5, false));
    Ok(())
}

#[test]
fn bounty_selection_completion_and_claim_use_own_state_and_rewards() -> Result<(), TaskBoardRefusal>
{
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::SelectBounty { slot: 0 },
            &ctx
        ),
        Err(TaskBoardRefusal::WrongState)
    );
    apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)?;
    assert_eq!(data.bounty.offers.len(), 3);
    assert_eq!(
        (
            data.bounty.offers[0].grade,
            data.bounty.offers[0].points,
            data.bounty.offers[0].experience
        ),
        (2, 12, 12000)
    );
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::SelectBounty { slot: 3 },
            &ctx
        ),
        Err(TaskBoardRefusal::InvalidInput)
    );
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SelectBounty { slot: 0 },
        &ctx,
    )?;
    assert_eq!(data.bounty.state, BountyStatus::Active);
    assert!(data.bounty.offers.is_empty());
    assert_eq!(
        apply(&mut data, &mut balances, TaskBoardAction::ClaimBounty, &ctx),
        Err(TaskBoardRefusal::WrongState)
    );
    let task = data
        .bounty
        .active
        .as_mut()
        .ok_or(TaskBoardRefusal::WrongState)?;
    task.current = task.required - 1;
    let race = task.race.clone();
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::CreditKill { race },
        &ctx,
    )?;
    assert_eq!(data.bounty.state, BountyStatus::Completed);
    assert_eq!(balances.bounty_points, 0);
    // Winter Update 2026 caps every credit at ten stored tokens (Crystal capped
    // only the daily claim); nine stored still receives the completed bounty's +1.
    ctx.reroll_tokens = 9;
    let effects = apply(&mut data, &mut balances, TaskBoardAction::ClaimBounty, &ctx)?;
    assert_eq!(
        (
            effects.experience,
            effects.reroll_tokens_granted,
            balances.bounty_points
        ),
        (12000, 1, 12)
    );
    assert_eq!(data.bounty.state, BountyStatus::Selection);
    assert!(data.bounty.active.is_none());
    assert_eq!(
        apply(&mut data, &mut balances, TaskBoardAction::ClaimBounty, &ctx),
        Err(TaskBoardRefusal::WrongState)
    );
    Ok(())
}

#[test]
fn bounty_grade_boundaries_match_owner_provisional_profile_and_crystal_rewards()
-> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let ctx = context(&catalogue);
    for (difficulty, min_exp, points) in [(0, 30, 3), (1, 70, 7), (2, 150, 16), (3, 300, 27)] {
        for (roll, grade, multiplier) in [
            (0, 2, 4),
            (99, 2, 4),
            (100, 1, 2),
            (599, 1, 2),
            (600, 0, 1),
            (9999, 0, 1),
        ] {
            let mut data = TaskBoardData::default();
            let mut balances = TaskBoardBalances::default();
            data.bounty.difficulty = difficulty;
            let mut count = 0;
            apply_action(
                &mut data,
                &mut balances,
                &TaskBoardAction::OpenBounty,
                &ctx,
                &mut |_| {
                    count += 1;
                    if count % 4 == 0 { roll } else { 0 }
                },
            )?;
            for offer in &data.bounty.offers {
                assert_eq!(
                    (offer.grade, offer.points, offer.experience),
                    (
                        grade,
                        points * multiplier,
                        100 * min_exp * u64::from(multiplier)
                    )
                );
            }
        }
    }
    Ok(())
}

#[test]
fn bounty_completion_preserves_existing_wide_token_owner() -> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    ctx.reroll_tokens = u64::from(u32::MAX) + 10;
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)?;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SelectBounty { slot: 0 },
        &ctx,
    )?;
    let task = data
        .bounty
        .active
        .as_mut()
        .ok_or(TaskBoardRefusal::WrongState)?;
    task.current = task.required - 1;
    let race = task.race.clone();
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::CreditKill { race },
        &ctx,
    )?;
    let effects = apply(&mut data, &mut balances, TaskBoardAction::ClaimBounty, &ctx)?;
    // A balance above the storage cap of 10 is kept but receives nothing.
    assert_eq!(effects.reroll_tokens_granted, 0);
    assert_eq!(
        ctx.reroll_tokens + u64::from(effects.reroll_tokens_granted),
        u64::from(u32::MAX) + 10
    );
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::RetiredDailyReroll,
            &ctx
        ),
        Err(TaskBoardRefusal::RetiredAction)
    );
    Ok(())
}

#[test]
fn difficulty_changes_wait_for_reroll_and_preserve_active_reward() -> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    ctx.reroll_tokens = 1;
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)?;
    let offers = data.bounty.offers.clone();
    ctx.level = 149;
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::ChangeBountyDifficulty { difficulty: 2 },
            &ctx
        ),
        Err(TaskBoardRefusal::LevelTooLow)
    );
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::ChangeBountyDifficulty { difficulty: 4 },
            &ctx
        ),
        Err(TaskBoardRefusal::InvalidInput)
    );
    assert_eq!(data.bounty.difficulty, 0);
    ctx.level = 400;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::ChangeBountyDifficulty { difficulty: 2 },
        &ctx,
    )?;
    assert_eq!(data.bounty.offers, offers);
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SelectBounty { slot: 0 },
        &ctx,
    )?;
    let mut selected = offers[0].clone();
    selected.difficulty = 2;
    assert_eq!(data.bounty.active, Some(selected.clone()));
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::ChangeBountyDifficulty { difficulty: 3 },
        &ctx,
    )?;
    assert_eq!(data.bounty.active, Some(selected));
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::RerollBounty,
        &ctx,
    )?;
    assert!(data.bounty.active.is_none());
    assert!(
        data.bounty
            .offers
            .iter()
            .all(|task| task.difficulty == 3 && task.required == 300 && task.points == 108)
    );
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::SetPreferred {
                slot: 1,
                race: Some(catalogue[0].race.clone())
            },
            &ctx
        ),
        Err(TaskBoardRefusal::WrongState)
    );
    Ok(())
}

#[test]
fn token_owner_boundary_keeps_capped_balance_and_claims_completed_bounty()
-> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)?;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SelectBounty { slot: 0 },
        &ctx,
    )?;
    let task = data
        .bounty
        .active
        .as_mut()
        .ok_or(TaskBoardRefusal::WrongState)?;
    task.current = task.required - 1;
    let race = task.race.clone();
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::CreditKill { race },
        &ctx,
    )?;
    let before = (data.clone(), balances.clone());
    let completed = data
        .bounty
        .active
        .as_ref()
        .ok_or(TaskBoardRefusal::WrongState)?
        .clone();
    for tokens in [
        MAX_REROLL_TOKENS,
        i64::MAX.unsigned_abs() - 1,
        i64::MAX.unsigned_abs(),
    ] {
        ctx.reroll_tokens = tokens;
        let (mut data, mut balances) = before.clone();
        let effects = apply(&mut data, &mut balances, TaskBoardAction::ClaimBounty, &ctx)?;
        assert_eq!(effects.reroll_tokens_granted, 0);
        assert_eq!(
            ctx.reroll_tokens + u64::from(effects.reroll_tokens_granted),
            tokens
        );
        assert_eq!(effects.experience, completed.experience);
        assert_eq!(
            balances.bounty_points,
            before.1.bounty_points + i64::from(completed.points)
        );
        assert_eq!(data.bounty.state, BountyStatus::Selection);
    }
    Ok(())
}

#[test]
fn master_bounties_require_400_for_new_rolls_and_pay_saved_completions()
-> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    ctx.level = 399;
    ctx.reroll_tokens = 1;
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    let master = TaskBoardAction::ChangeBountyDifficulty { difficulty: 3 };
    assert_eq!(
        apply(&mut data, &mut balances, master.clone(), &ctx),
        Err(TaskBoardRefusal::LevelTooLow)
    );
    ctx.level = 400;
    apply(&mut data, &mut balances, master, &ctx)?;
    apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)?;
    let roll = apply(
        &mut data,
        &mut balances,
        TaskBoardAction::RerollBounty,
        &ctx,
    )?;
    assert_eq!(roll.reroll_tokens_spent, 1);
    assert!(data.bounty.offers.iter().all(|offer| offer.difficulty == 3));
    let reward = data.bounty.offers[0].clone();
    ctx.level = 399;
    let before = (data.clone(), balances.clone());
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::RerollBounty,
            &ctx
        ),
        Err(TaskBoardRefusal::LevelTooLow)
    );
    assert_eq!((&data, &balances), (&before.0, &before.1));
    let mut unopened = TaskBoardData::default();
    unopened.bounty.difficulty = 3;
    assert_eq!(
        apply(
            &mut unopened,
            &mut balances,
            TaskBoardAction::OpenBounty,
            &ctx
        ),
        Err(TaskBoardRefusal::LevelTooLow)
    );
    assert_eq!(unopened.bounty.state, BountyStatus::None);
    assert!(unopened.bounty.offers.is_empty());
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SelectBounty { slot: 0 },
        &ctx,
    )?;
    let task = data
        .bounty
        .active
        .as_mut()
        .ok_or(TaskBoardRefusal::WrongState)?;
    task.current = task.required - 1;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::CreditKill {
            race: reward.race.clone(),
        },
        &ctx,
    )?;
    assert_eq!(data.bounty.state, BountyStatus::Completed);
    for (preferred, next) in [(3, 2), (1, 1)] {
        let mut data = data.clone();
        let mut balances = balances.clone();
        if preferred != 3 {
            apply(
                &mut data,
                &mut balances,
                TaskBoardAction::ChangeBountyDifficulty {
                    difficulty: preferred,
                },
                &ctx,
            )?;
        }
        let claim_context = TaskBoardContext {
            creatures: &[],
            ..ctx
        };
        let claim = apply(
            &mut data,
            &mut balances,
            TaskBoardAction::ClaimBounty,
            &claim_context,
        )?;
        assert_eq!(claim.experience, reward.experience);
        assert_eq!(balances.bounty_points, i64::from(reward.points));
        assert_eq!(claim.reroll_tokens_granted, 1);
        assert_eq!(data.bounty.state, BountyStatus::None);
        assert_eq!(data.bounty.difficulty, next);
        assert!(data.bounty.active.is_none());
        assert_eq!(
            apply(&mut data, &mut balances, TaskBoardAction::ClaimBounty, &ctx),
            Err(TaskBoardRefusal::WrongState)
        );
        apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)?;
        assert_eq!(data.bounty.offers.len(), 3);
        assert!(
            data.bounty
                .offers
                .iter()
                .all(|offer| offer.difficulty == next)
        );
    }
    Ok(())
}

#[test]
fn bounty_open_uses_vocation_and_reroll_preserves_difficulty_after_level_loss()
-> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    ctx.reroll_tokens = 1;
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    ctx.level = 8;
    ctx.has_vocation = false;
    assert_eq!(
        apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx),
        Err(TaskBoardRefusal::WrongState)
    );
    assert_eq!(data, TaskBoardData::default());
    ctx.has_vocation = true;
    ctx.level = 7;
    apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)?;
    assert_eq!(
        data.bounty.offers.len(),
        3,
        "a mainland character may open after losing a level"
    );
    ctx.level = 30;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::ChangeBountyDifficulty { difficulty: 1 },
        &ctx,
    )?;
    ctx.level = 29;
    apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)?;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::RerollBounty,
        &ctx,
    )?;
    assert!(
        data.bounty
            .offers
            .iter()
            .all(|task| task.difficulty == 1 && task.required == 100)
    );
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::ChangeBountyDifficulty { difficulty: 1 },
            &ctx
        ),
        Err(TaskBoardRefusal::LevelTooLow)
    );
    Ok(())
}

#[test]
fn bounty_rerolls_always_spend_one_token_and_refuse_without_mutating_state()
-> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)?;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SelectBounty { slot: 0 },
        &ctx,
    )?;
    for now in [0, 1_800_000_000, i64::MAX] {
        ctx.now_unix_seconds = now;
        let before = (data.clone(), balances.clone());
        assert_eq!(
            apply(
                &mut data,
                &mut balances,
                TaskBoardAction::RerollBounty,
                &ctx
            ),
            Err(TaskBoardRefusal::InsufficientResources)
        );
        assert_eq!((&data, &balances), (&before.0, &before.1));
        ctx.reroll_tokens = 1;
        let effects = apply(
            &mut data,
            &mut balances,
            TaskBoardAction::RerollBounty,
            &ctx,
        )?;
        assert_eq!(effects.reroll_tokens_spent, 1);
        assert_eq!(effects.reroll_tokens_granted, 0);
        assert_eq!(data.bounty.state, BountyStatus::Selection);
        assert_eq!(data.bounty.offers.len(), 3);
        ctx.reroll_tokens = 0;
    }
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::RetiredDailyReroll,
            &ctx
        ),
        Err(TaskBoardRefusal::RetiredAction)
    );
    Ok(())
}

#[test]
fn bounty_reroll_doubles_the_skipped_creature_bonus_and_preserves_saved_misses()
-> Result<(), TaskBoardRefusal> {
    let policy = elite::Policy::checked_in()?;
    // Draw the first value that would have been ordinary after one pre-Winter miss.
    let boundary = policy
        .base_basis_points
        .iter()
        .chain(&policy.increment_basis_points)
        .sum::<u32>();
    let draw = &mut |width| if width == 10_000 { boundary } else { 0 };
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    ctx.reroll_tokens = 1;
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    apply_action(
        &mut data,
        &mut balances,
        &TaskBoardAction::OpenBounty,
        &ctx,
        draw,
    )?;
    assert_eq!(data.bounty.offers.len(), 3);
    assert!(data.bounty.offers.iter().all(|offer| offer.grade == 0));

    let effects = apply_action(
        &mut data,
        &mut balances,
        &TaskBoardAction::RerollBounty,
        &ctx,
        draw,
    )?;
    assert_eq!(effects.reroll_tokens_spent, 1);
    assert!(
        data.bounty
            .offers
            .iter()
            .all(|offer| { offer.grade == 1 && data.bounty.rarity.get(&offer.race) == Some(&1) })
    );

    let race = data.bounty.offers[0].race.clone();
    let saved_misses = 70;
    data.bounty.rarity.insert(race.clone(), saved_misses);
    let reopened = data.bounty.clone();
    apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)?;
    assert_eq!(data.bounty, reopened);
    apply_action(
        &mut data,
        &mut balances,
        &TaskBoardAction::RerollBounty,
        &ctx,
        draw,
    )?;
    assert_eq!(data.bounty.rarity.get(&race), Some(&saved_misses));
    Ok(())
}

#[test]
fn historical_bounty_timer_never_grants_a_free_reroll() -> Result<(), Box<dyn std::error::Error>> {
    let catalogue = creatures();
    let ctx = context(&catalogue);
    let mut legacy = serde_json::to_value(TaskBoardData::default())?;
    legacy["bounty"]["next_free_reroll_unix"] = serde_json::json!(0);
    let mut data: TaskBoardData = serde_json::from_value(legacy)?;
    assert_eq!(data, TaskBoardData::default());
    assert!(
        serde_json::to_value(&data)?["bounty"]
            .get("next_free_reroll_unix")
            .is_none()
    );
    assert_eq!(
        apply(
            &mut data,
            &mut TaskBoardBalances::default(),
            TaskBoardAction::RerollBounty,
            &ctx
        ),
        Err(TaskBoardRefusal::InsufficientResources)
    );
    Ok(())
}

#[test]
fn preferred_lists_unlock_in_order_and_clear_costs_ten() -> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    assert!(data.bounty.lists[0].unlocked);
    assert_eq!(
        apply(&mut data, &mut balances, TaskBoardAction::UnlockList, &ctx),
        Err(TaskBoardRefusal::InsufficientResources)
    );
    balances.bounty_points = 3_000;
    for (slot, balance) in [(1, 2700), (2, 2100), (3, 1200), (4, 0)] {
        apply(&mut data, &mut balances, TaskBoardAction::UnlockList, &ctx)?;
        assert!(data.bounty.lists[slot].unlocked);
        assert_eq!(balances.bounty_points, balance);
    }
    assert_eq!(
        apply(&mut data, &mut balances, TaskBoardAction::UnlockList, &ctx),
        Err(TaskBoardRefusal::LimitReached)
    );
    let race = catalogue[5].race.clone();
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SetPreferred {
            slot: 0,
            race: Some(race.clone()),
        },
        &ctx,
    )?;
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::SetPreferred {
                slot: 0,
                race: None
            },
            &ctx
        ),
        Err(TaskBoardRefusal::InsufficientResources)
    );
    balances.bounty_points = 10;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SetPreferred {
            slot: 0,
            race: None,
        },
        &ctx,
    )?;
    assert_eq!(balances.bounty_points, 0);
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SetPreferred {
            slot: 0,
            race: None,
        },
        &ctx,
    )?;
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::SetPreferred {
                slot: 5,
                race: Some(race)
            },
            &ctx
        ),
        Err(TaskBoardRefusal::InvalidInput)
    );
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::SetUnwanted {
                slot: 0,
                race: Some("unknown".to_owned())
            },
            &ctx
        ),
        Err(TaskBoardRefusal::InvalidInput)
    );
    Ok(())
}

#[test]
fn unwanted_overrides_preferred_and_preferred_bypasses_only_stars() -> Result<(), TaskBoardRefusal>
{
    let mut catalogue = creatures();
    // Put a hard, preferred creature first so the deterministic draw selects it.
    catalogue[0].bestiary_stars = 5;
    let mut ctx = context(&catalogue);
    ctx.reroll_tokens = 1;
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    let race = catalogue[0].race.clone();
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SetPreferred {
            slot: 0,
            race: Some(race.clone()),
        },
        &ctx,
    )?;
    apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)?;
    assert_eq!(data.bounty.offers[0].race, race);
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SetUnwanted {
            slot: 0,
            race: Some(race.clone()),
        },
        &ctx,
    )?;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::RerollBounty,
        &ctx,
    )?;
    assert!(data.bounty.offers.iter().all(|task| task.race != race));
    Ok(())
}

#[test]
fn shop_items_cosmetics_and_progressive_promotions_use_sourced_prices()
-> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::BuyShop { offer: 10 },
            &ctx
        ),
        Err(TaskBoardRefusal::InsufficientResources)
    );
    balances.points = 1_000_000;
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::BuyShop { offer: 1 },
            &ctx
        ),
        Err(TaskBoardRefusal::RequiresOutfit)
    );
    let effects = apply(
        &mut data,
        &mut balances,
        TaskBoardAction::BuyShop { offer: 0 },
        &ctx,
    )?;
    assert_eq!(effects.outfit, Some((1907, 0)));
    assert_eq!(balances.points, 900_000);
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::BuyShop { offer: 0 },
            &ctx
        ),
        Err(TaskBoardRefusal::AlreadyPurchased)
    );
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::BuyShop { offer: 1 },
            &ctx
        )?
        .outfit,
        Some((1907, 1))
    );
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::BuyShop { offer: 6 },
            &ctx
        )?
        .mount,
        Some(1908)
    );
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::BuyShop { offer: 10 },
            &ctx
        )?
        .grant_items,
        vec![TaskBoardItemQuantity {
            item_id: 36753,
            amount: 1
        }]
    );
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::BuyShop { offer: 22 },
            &ctx
        )?
        .grant_items,
        vec![TaskBoardItemQuantity {
            item_id: 32795,
            amount: 1
        }],
        "one headboard kit places both bed parts"
    );
    let points = balances.points;
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::BuyShop { offer: 23 },
            &ctx
        )?
        .promotion_points,
        1
    );
    assert_eq!(balances.points, points - 100);
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::BuyShop { offer: 23 },
        &ctx,
    )?;
    assert_eq!(balances.points, points - 300);
    assert_eq!(data.promotion_points, 2);
    data.promotion_points = 50;
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::BuyShop { offer: 23 },
            &ctx
        ),
        Err(TaskBoardRefusal::LimitReached)
    );
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::BuyShop { offer: 24 },
            &ctx
        ),
        Err(TaskBoardRefusal::InvalidInput)
    );
    Ok(())
}

#[test]
fn talisman_upgrade_and_active_gate_are_bounty_specific() -> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::RetiredTalismanPurchase,
            &ctx
        ),
        Err(TaskBoardRefusal::RetiredAction)
    );
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::UpgradeTalisman { path: 0 },
            &ctx
        ),
        Err(TaskBoardRefusal::InsufficientResources)
    );
    balances.bounty_points = 10_000;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::UpgradeTalisman { path: 0 },
        &ctx,
    )?;
    assert_eq!(
        (balances.talisman_levels[0], balances.bounty_points),
        (1, 9995)
    );
    // PR #2764 answer 6542770501 preserves the previously accepted NEWS-HIST-TALISMAN-1 profile.
    balances.talisman_levels[0] = 355;
    balances.talisman_levels[3] = 355;
    for path in [0, 3] {
        assert_eq!(
            apply(
                &mut data,
                &mut balances,
                TaskBoardAction::UpgradeTalisman { path },
                &ctx
            ),
            Err(TaskBoardRefusal::LimitReached)
        );
    }
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::UpgradeTalisman { path: 4 },
            &ctx
        ),
        Err(TaskBoardRefusal::InvalidInput)
    );
    let mut tracks = BTreeMap::new();
    balances.store_into_tracks(&mut tracks);
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::StartWeekly { difficulty: 0 },
        &ctx,
    )?;
    let race = data
        .weekly
        .as_ref()
        .ok_or(TaskBoardRefusal::WrongState)?
        .kills[0]
        .race
        .clone();
    assert_eq!(
        data.active_talisman_bonuses(&tracks, &race, true),
        [0; 4],
        "a weekly target never activates the talisman"
    );
    apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)?;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SelectBounty { slot: 0 },
        &ctx,
    )?;
    let task = data
        .bounty
        .active
        .as_ref()
        .ok_or(TaskBoardRefusal::WrongState)?;
    let race = task.race.clone();
    assert_eq!(
        data.active_talisman_bonuses(&tracks, &race, true),
        [5000, 0, 0, 10000]
    );
    assert_eq!(data.active_talisman_bonuses(&tracks, &race, false), [0; 4]);
    assert_eq!(
        data.active_talisman_bonuses(&tracks, "unrelated", true),
        [0; 4]
    );
    data.bounty.state = BountyStatus::Completed;
    assert_eq!(data.active_talisman_bonuses(&tracks, &race, true), [0; 4]);
    Ok(())
}

#[test]
fn malformed_random_or_missing_catalogue_never_mutates_state() -> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    assert_eq!(
        apply_action(
            &mut data,
            &mut balances,
            &TaskBoardAction::StartWeekly { difficulty: 0 },
            &ctx,
            &mut |upper| upper
        ),
        Err(TaskBoardRefusal::InvalidRandomDraw)
    );
    assert_eq!(data, TaskBoardData::default());
    assert_eq!(balances, TaskBoardBalances::default());
    let ctx = context(&[]);
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::StartWeekly { difficulty: 0 },
            &ctx
        ),
        Err(TaskBoardRefusal::MissingCatalogue)
    );
    assert_eq!(data, TaskBoardData::default());
    assert_eq!(
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::RefuseLegacy { action: 1, task: 1 },
            &ctx
        ),
        Err(TaskBoardRefusal::RetiredAction)
    );
    Ok(())
}

#[test]
fn all_delivery_definitions_are_unique_and_quantities_are_positive() {
    assert_eq!(DELIVERY_ITEMS.len(), 489);
    assert!(
        DELIVERY_ITEMS.iter().all(|item| item.item_id > 0
            && *item.quantity.start() > 0
            && !item.quantity.is_empty())
    );
    assert_eq!(
        DELIVERY_ITEMS
            .iter()
            .map(|item| item.item_id)
            .collect::<BTreeSet<_>>()
            .len(),
        489
    );
}

#[test]
fn weekly_delivery_quantities_follow_authored_item_ranges_across_seeds()
-> Result<(), TaskBoardRefusal> {
    let creatures = creatures();
    let mut ctx = context(&creatures);
    ctx.level = 400;
    let item_count =
        u32::try_from(DELIVERY_ITEMS.len()).map_err(|_| TaskBoardRefusal::MissingCatalogue)?;
    for difficulty in 0..=3 {
        for seed in 0..item_count {
            // Force every item into the first slot, then exercise both inclusive
            // endpoints for that item and the remaining generated deliveries.
            for upper_endpoint in [false, true] {
                let mut data = TaskBoardData::default();
                apply_action(
                    &mut data,
                    &mut TaskBoardBalances::default(),
                    &TaskBoardAction::StartWeekly { difficulty },
                    &ctx,
                    &mut |upper| {
                        if upper == item_count {
                            seed
                        } else if upper_endpoint {
                            upper - 1
                        } else {
                            0
                        }
                    },
                )?;
                let board = data.weekly.ok_or(TaskBoardRefusal::WrongState)?;
                for (index, delivery) in board.deliveries.iter().enumerate() {
                    let item = DELIVERY_ITEMS
                        .iter()
                        .find(|item| item.item_id == delivery.item_id)
                        .ok_or(TaskBoardRefusal::MissingCatalogue)?;
                    assert!(item.quantity.contains(&delivery.required), "{delivery:?}");
                    if index == 0 {
                        let expected = if upper_endpoint {
                            item.quantity.end()
                        } else {
                            item.quantity.start()
                        };
                        assert_eq!(delivery.required, *expected, "{delivery:?}");
                    }
                }
            }
        }
    }
    assert!(!DELIVERY_ITEMS.iter().any(|item| item.item_id == 3509));
    // Saved assignments that still name the retired inkwell stay supported.
    assert!(RETIRED_DELIVERY_ITEMS.contains(&3509));
    for (item_id, expected) in [
        (18924, 10..=20),
        (27593, 100..=200),
        (28568, 250..=500),
        (43859, 5..=10),
        (33929, 25..=50),
        (33932, 25..=50),
        (33933, 25..=50),
        (33935, 10..=20),
        (33936, 25..=50),
        (33937, 25..=50),
        (34014, 10..=20),
        (34138, 25..=50),
        (34139, 25..=50),
        (34142, 25..=50),
        (34143, 10..=20),
        (34144, 10..=20),
        (34145, 25..=50),
        (34146, 25..=50),
        (34148, 25..=50),
        (34149, 25..=50),
        (36781, 25..=50),
        (36782, 25..=50),
        (36783, 10..=20),
        (36784, 25..=50),
        (36787, 10..=20),
        (36788, 25..=50),
        (40527, 10..=20),
        (40528, 25..=50),
        (43847, 5..=10),
        (43856, 10..=10),
        (43857, 10..=20),
        (43858, 10..=20),
        (44438, 50..=100),
        (44439, 100..=200),
        (44440, 50..=100),
        (44736, 50..=100),
        (44737, 25..=50),
        (44738, 100..=200),
        (44739, 25..=50),
        (44740, 50..=100),
        (44741, 25..=50),
        (44742, 25..=50),
        (51428, 10..=20),
        (53002, 25..=50),
        (53003, 25..=50),
        (53004, 25..=50),
        (54355, 25..=50),
        (54356, 25..=50),
        (54357, 10..=20),
        (54358, 25..=50),
        (54359, 25..=50),
        (54360, 10..=20),
        (54361, 10..=20),
        (54363, 10..=20),
        (54364, 10..=20),
        (54639, 10..=20),
    ] {
        assert_eq!(
            DELIVERY_ITEMS
                .iter()
                .find(|item| item.item_id == item_id)
                .map(|item| &item.quantity),
            Some(&expected)
        );
    }
    Ok(())
}

#[test]
fn grappling_hook_delivery_uses_approved_portable_source_id() -> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    assert!(!DELIVERY_ITEMS.iter().any(|item| item.item_id == 5800));
    let hook_index = DELIVERY_ITEMS
        .iter()
        .position(|item| item.item_id == 35588)
        .ok_or(TaskBoardRefusal::MissingCatalogue)?;
    let hook_index = u32::try_from(hook_index).map_err(|_| TaskBoardRefusal::InvalidInput)?;
    let item_count =
        u32::try_from(DELIVERY_ITEMS.len()).map_err(|_| TaskBoardRefusal::MissingCatalogue)?;
    apply_action(
        &mut data,
        &mut balances,
        &TaskBoardAction::StartWeekly { difficulty: 0 },
        &ctx,
        &mut |upper| if upper == item_count { hook_index } else { 0 },
    )?;
    let board = data.weekly.as_ref().ok_or(TaskBoardRefusal::WrongState)?;
    assert_eq!(
        board
            .deliveries
            .first()
            .map(|task| (task.item_id, task.required)),
        Some((35588, 50))
    );
    let effects = apply(
        &mut data,
        &mut balances,
        TaskBoardAction::Deliver { slot: 0 },
        &ctx,
    )?;
    assert_eq!(
        effects.consume_items,
        vec![TaskBoardItemQuantity {
            item_id: 35588,
            amount: 50
        }]
    );
    Ok(())
}

#[test]
fn shop_kit_targets_include_non_pickupable_cerberus() {
    let targets: Vec<_> = SHOP_OFFERS
        .iter()
        .filter(|offer| offer.requires_decoration_kit())
        .map(|offer| (offer.id, offer.appearance_or_item))
        .collect();
    assert_eq!(
        targets,
        vec![
            (10, 36753),
            (11, 31465),
            (12, 32753),
            (13, 32756),
            (14, 36748),
            (15, 36749),
            (16, 32752),
            (17, 32755),
            (18, 32754),
            (19, 32751),
            (20, 32918),
            (21, 32943),
            (22, 32795)
        ]
    );
    assert_eq!(SHOP_OFFERS[11].appearance_or_item, 31465);
    assert!(SHOP_OFFERS[11].requires_decoration_kit());
    assert_eq!(SHOP_OFFERS[11].points, 75_000);
}

#[test]
fn balances_round_trip_existing_quest_tracks_without_overwriting_other_quests() {
    let balances = TaskBoardBalances {
        points: 42,
        bounty_points: 7,
        elite_bounty_points: 31,
        soulseals: 3,
        talisman_levels: [1, 2, 3, 4],
    };
    let mut tracks = BTreeMap::from([("oteryn:other/quest".to_owned(), 99)]);
    balances.store_into_tracks(&mut tracks);
    assert_eq!(TaskBoardBalances::from_tracks(&tracks), balances);
    assert_eq!(tracks.get("oteryn:other/quest"), Some(&99));
}

#[test]
fn weekly_balances_cross_legacy_billion_bound_and_refuse_owner_overflow()
-> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    let mut pending = TaskBoardData::default();
    let mut initial = TaskBoardBalances::default();
    apply(
        &mut pending,
        &mut initial,
        TaskBoardAction::StartWeekly { difficulty: 0 },
        &ctx,
    )?;
    apply(
        &mut pending,
        &mut initial,
        TaskBoardAction::Deliver { slot: 0 },
        &ctx,
    )?;
    ctx.period += 1;
    for (points, soulseals, succeeds) in [
        (1_000_000_000 - 25, 0, true),
        (i64::MAX - 75, i64::from(MAX_SOULSEALS) - 1, true),
        (i64::MAX - 74, i64::from(MAX_SOULSEALS) - 1, false),
        (100, i64::from(MAX_SOULSEALS), false),
    ] {
        let mut data = pending.clone();
        let mut balances = TaskBoardBalances {
            points,
            soulseals,
            ..TaskBoardBalances::default()
        };
        let before = (data.clone(), balances.clone());
        let result = apply(&mut data, &mut balances, TaskBoardAction::Query, &ctx);
        if succeeds {
            result?;
            assert_eq!(
                (balances.points, balances.soulseals),
                (points + 75, soulseals + 1)
            );
            let paid = (data.clone(), balances.clone());
            apply(&mut data, &mut balances, TaskBoardAction::Query, &ctx)?;
            assert_eq!(
                (data, balances),
                paid,
                "settled rewards are not credited twice"
            );
        } else {
            assert_eq!(result, Err(TaskBoardRefusal::ArithmeticOverflow));
            assert_eq!(
                (&data, &balances),
                (&before.0, &before.1),
                "seal overflow must also roll back the hunting points addition"
            );
            assert_eq!(
                apply(&mut data, &mut balances, TaskBoardAction::Query, &ctx),
                Err(TaskBoardRefusal::ArithmeticOverflow)
            );
            assert_eq!((data, balances), before);
        }
    }
    Ok(())
}

#[test]
fn bounty_points_last_valid_reward_then_overflow_keeps_completed_task()
-> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let ctx = context(&catalogue);
    let mut completed = TaskBoardData::default();
    let mut initial = TaskBoardBalances::default();
    apply(
        &mut completed,
        &mut initial,
        TaskBoardAction::OpenBounty,
        &ctx,
    )?;
    apply(
        &mut completed,
        &mut initial,
        TaskBoardAction::SelectBounty { slot: 0 },
        &ctx,
    )?;
    let task = completed
        .bounty
        .active
        .as_mut()
        .ok_or(TaskBoardRefusal::WrongState)?;
    task.current = task.required - 1;
    let race = task.race.clone();
    let reward = i64::from(task.points);
    apply(
        &mut completed,
        &mut initial,
        TaskBoardAction::CreditKill { race },
        &ctx,
    )?;
    for succeeds in [true, false] {
        let mut data = completed.clone();
        let mut balances = TaskBoardBalances {
            bounty_points: i64::from(MAX_BOUNTY_POINTS) - reward + i64::from(!succeeds),
            ..TaskBoardBalances::default()
        };
        let before = (data.clone(), balances.clone());
        let result = apply(&mut data, &mut balances, TaskBoardAction::ClaimBounty, &ctx);
        if succeeds {
            let effects = result?;
            assert_eq!(balances.bounty_points, i64::from(MAX_BOUNTY_POINTS));
            assert_eq!(effects.reroll_tokens_granted, 1);
            let claimed = (data.clone(), balances.clone());
            assert_eq!(
                apply(&mut data, &mut balances, TaskBoardAction::ClaimBounty, &ctx),
                Err(TaskBoardRefusal::WrongState)
            );
            assert_eq!((data, balances), claimed);
        } else {
            assert_eq!(result, Err(TaskBoardRefusal::ArithmeticOverflow));
            assert_eq!((&data, &balances), (&before.0, &before.1));
            assert_eq!(
                apply(&mut data, &mut balances, TaskBoardAction::ClaimBounty, &ctx),
                Err(TaskBoardRefusal::ArithmeticOverflow)
            );
            assert_eq!(
                (data, balances),
                before,
                "overflow preserves completed reward and all balances"
            );
        }
    }
    Ok(())
}

#[test]
fn elite_toggle_overflow_preserves_every_offer_and_skips_random_draws()
-> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut funds = TaskBoardBalances::default();
    apply(&mut data, &mut funds, TaskBoardAction::OpenBounty, &ctx)?;
    data.bounty.offers[1].experience = u64::MAX;
    let original = (data.clone(), funds.clone());
    let mut draws = 0;
    assert_eq!(
        apply_action(
            &mut data,
            &mut funds,
            &TaskBoardAction::SetElite { enabled: true },
            &ctx,
            &mut |_| {
                draws += 1;
                0
            }
        ),
        Err(TaskBoardRefusal::ArithmeticOverflow)
    );
    assert_eq!(draws, 0);
    assert_eq!((data, funds), original);
    Ok(())
}

#[test]
fn elite_offers_toggle_in_place_and_freeze_on_selection() -> Result<(), Box<dyn std::error::Error>>
{
    let policy = elite::Policy::checked_in().map_err(|e| format!("{e:?}"))?;
    assert_eq!(policy.weights(0), [500, 100, 0]);
    assert_eq!(policy.weights(20), [4500, 2000, 400]);
    assert_eq!(policy.grade(0, 1), 2);
    assert_eq!(policy.grade(1, 1), 3);
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    ctx.reroll_tokens = 1;
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    let mut run = |data: &mut TaskBoardData, action| {
        apply(data, &mut balances, action, &ctx).map_err(|e| format!("{e:?}"))
    };
    run(&mut data, TaskBoardAction::OpenBounty)?;
    let original = data.bounty.offers.clone();
    run(&mut data, TaskBoardAction::SetElite { enabled: true })?;
    for (offer, previous) in data.bounty.offers.iter().zip(&original) {
        assert_eq!(offer.experience, previous.experience * 2);
        assert!(offer.elite && offer.dust > 0);
    }
    let enabled = data.bounty.clone();
    run(&mut data, TaskBoardAction::SetElite { enabled: true })?;
    assert_eq!(data.bounty, enabled);
    run(&mut data, TaskBoardAction::SetElite { enabled: false })?;
    assert_eq!(data.bounty.offers, original);
    assert_eq!(data.bounty.rarity, enabled.rarity);
    run(&mut data, TaskBoardAction::SetElite { enabled: true })?;
    run(&mut data, TaskBoardAction::RerollBounty)?;
    assert!(data.bounty.offers.iter().all(|task| task.elite
        && task.grade == 3
        && task.points == 24
        && task.experience == 48000
        && task.dust == 8));
    let selected = data.bounty.offers[0].clone();
    let other = data.bounty.offers[1].race.clone();
    let loaded: TaskBoardData = serde_json::from_slice(&serde_json::to_vec(&data)?)?;
    assert_eq!(loaded, data);
    run(&mut data, TaskBoardAction::SelectBounty { slot: 0 })?;
    let locked = data.clone();
    assert!(run(&mut data, TaskBoardAction::SetElite { enabled: false }).is_err());
    assert_eq!(data, locked);
    assert!(
        data.bounty
            .active
            .as_ref()
            .is_some_and(|task| task.elite && task.experience == selected.experience)
    );
    assert!(!data.bounty.rarity.contains_key(&selected.race));
    assert_eq!(data.bounty.rarity.get(&other), Some(&2));
    Ok(())
}

/// Roll Elite offers at a fixed rarity build-up and grade roll.
fn rolled_elite_board(
    ctx: &TaskBoardContext<'_>,
    difficulty: u8,
    misses: u16,
    roll: u32,
) -> Result<TaskBoardData, TaskBoardRefusal> {
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    data.bounty.difficulty = difficulty;
    data.bounty.elite = true;
    for creature in ctx.creatures {
        data.bounty.rarity.insert(creature.race.clone(), misses);
    }
    let mut count = 0;
    apply_action(
        &mut data,
        &mut balances,
        &TaskBoardAction::OpenBounty,
        ctx,
        &mut |_| {
            count += 1;
            if count % 4 == 0 { roll - 1 } else { 0 }
        },
    )?;
    Ok(data)
}

#[test]
fn elite_claim_uses_frozen_tier_and_preserves_a_completed_reward_on_overflow()
-> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut funds = TaskBoardBalances::default();
    data.bounty.elite = true;
    apply(&mut data, &mut funds, TaskBoardAction::OpenBounty, &ctx)?;
    let offer = &mut data.bounty.offers[0];
    assert_eq!((offer.grade, offer.points), (2, 12));
    // The pre-Winter Beginner award was five dust before the Gold multiplier.
    offer.dust = 20;
    apply(
        &mut data,
        &mut funds,
        TaskBoardAction::ChangeBountyDifficulty { difficulty: 3 },
        &ctx,
    )?;
    apply(
        &mut data,
        &mut funds,
        TaskBoardAction::SelectBounty { slot: 0 },
        &ctx,
    )?;
    assert_eq!(data.bounty.active.as_ref().map(|task| task.dust), Some(20));
    data.bounty.state = BountyStatus::Completed;
    funds.elite_bounty_points = i64::from(MAX_BOUNTY_POINTS) - 3;
    let pending = (data.clone(), funds.clone());
    assert_eq!(
        apply(&mut data, &mut funds, TaskBoardAction::ClaimBounty, &ctx),
        Err(TaskBoardRefusal::ArithmeticOverflow)
    );
    assert_eq!((&data, &funds), (&pending.0, &pending.1));
    funds.elite_bounty_points = 0;
    apply(&mut data, &mut funds, TaskBoardAction::ClaimBounty, &ctx)?;
    assert_eq!((funds.bounty_points, funds.elite_bounty_points), (12, 4));
    assert_eq!(
        apply(&mut data, &mut funds, TaskBoardAction::ClaimBounty, &ctx),
        Err(TaskBoardRefusal::WrongState)
    );
    assert_eq!(funds.elite_bounty_points, 4);
    Ok(())
}

#[test]
fn elite_claim_points_and_offer_dust_match_every_released_tier_and_grade()
-> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let ctx = context(&catalogue);
    for (tier, ordinary_points, elite_points) in [(0, 3, 1), (1, 7, 10), (2, 16, 30), (3, 27, 60)] {
        for (grade, misses, roll, multiplier) in [
            (0, 0, 10_000, 1),
            (1, 70, 5_000, 2),
            (2, 70, 501, 4),
            (3, 70, 1, 8),
        ] {
            let mut data = rolled_elite_board(&ctx, tier, misses, roll)?;
            let mut funds = TaskBoardBalances::default();
            assert_eq!(data.bounty.offers.len(), 3);
            for offer in &data.bounty.offers {
                assert_eq!(
                    (offer.grade, offer.points, offer.dust),
                    (
                        grade,
                        ordinary_points * multiplier,
                        elite_points * multiplier
                    )
                );
            }
            apply(
                &mut data,
                &mut funds,
                TaskBoardAction::SelectBounty { slot: 0 },
                &ctx,
            )?;
            data.bounty.state = BountyStatus::Completed;
            apply(&mut data, &mut funds, TaskBoardAction::ClaimBounty, &ctx)?;
            assert_eq!(
                (funds.bounty_points, funds.elite_bounty_points),
                (
                    i64::from(ordinary_points * multiplier),
                    i64::from(elite_points * multiplier)
                )
            );
        }
    }
    Ok(())
}

#[test]
fn bounty_rarity_caps_75_20_5_and_always_at_least_silver() -> Result<(), TaskBoardRefusal> {
    let policy = elite::Policy::checked_in()?;
    let capped = policy.weights(u16::MAX);
    assert_eq!(capped, [7_500, 2_000, 500]);
    assert_eq!(capped.iter().sum::<u32>(), 10_000);
    // Rerolling the same unchosen offers forever stops at the cap of every grade.
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    ctx.reroll_tokens = 1;
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)?;
    for _ in 0..200 {
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::RerollBounty,
            &ctx,
        )?;
    }
    let race = data.bounty.offers[0].race.clone();
    let stored = data.bounty.rarity.get(&race).copied().unwrap_or(0);
    assert_eq!(policy.weights(stored), capped);
    for roll in 1..=10_000 {
        assert!(
            policy.grade(stored, roll) >= 1,
            "roll {roll} rolled ordinary"
        );
    }
    let catalogue = creatures();
    let board = rolled_elite_board(&context(&catalogue), 0, stored, 10_000)?;
    assert_eq!(board.bounty.offers.len(), 3);
    assert!(
        board
            .bounty
            .offers
            .iter()
            .all(|offer| (offer.grade, offer.dust) == (1, 2))
    );
    Ok(())
}

#[test]
fn platinum_needs_one_miss() -> Result<(), TaskBoardRefusal> {
    let policy = elite::Policy::checked_in()?;
    assert!((1..=10_000).all(|roll| policy.grade(0, roll) != 3));
    assert_eq!(policy.grade(1, 1), 3);
    let catalogue = creatures();
    let board = rolled_elite_board(&context(&catalogue), 3, 0, 1)?;
    assert_eq!(board.bounty.offers[0].grade, 2);
    Ok(())
}

/// Completes one selected bounty and claims it with `tokens` stored.
fn claim_with_tokens(tokens: u64) -> Result<(TaskBoardEffects, TaskBoardData), TaskBoardRefusal> {
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    ctx.reroll_tokens = tokens;
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)?;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SelectBounty { slot: 0 },
        &ctx,
    )?;
    let task = data
        .bounty
        .active
        .as_mut()
        .ok_or(TaskBoardRefusal::WrongState)?;
    task.current = task.required - 1;
    let race = task.race.clone();
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::CreditKill { race },
        &ctx,
    )?;
    let effects = apply(&mut data, &mut balances, TaskBoardAction::ClaimBounty, &ctx)?;
    Ok((effects, data))
}

#[test]
fn bounty_reroll_token_cap_10() -> Result<(), TaskBoardRefusal> {
    // Winter Update 2026 client: "You can store up to 10 Reroll Tokens at a time."
    assert_eq!(MAX_REROLL_TOKENS, 10);
    for (stored, granted) in [(0, 1), (9, 1), (10, 0), (11, 0)] {
        let (effects, data) = claim_with_tokens(stored)?;
        assert_eq!(effects.reroll_tokens_granted, granted, "stored {stored}");
        // The claim itself still pays out and opens the next selection.
        assert!(effects.experience > 0);
        assert_eq!(data.bounty.state, BountyStatus::Selection);
    }
    Ok(())
}

#[test]
fn bounty_offer_provenance_distinguishes_baseline_and_bonus()
-> Result<(), Box<dyn std::error::Error>> {
    let catalogue = creatures();
    let ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    data.bounty
        .rarity
        .extend(catalogue.iter().map(|creature| (creature.race.clone(), 1)));

    let mut draws = [0, 0, 0, 99, 0, 0, 0, 600, 0, 0, 0, 9999].into_iter();
    apply_action(
        &mut data,
        &mut balances,
        &TaskBoardAction::OpenBounty,
        &ctx,
        &mut |_| draws.next().unwrap_or(u32::MAX),
    )
    .map_err(|error| format!("{error:?}"))?;
    assert_eq!(draws.next(), None);
    let rolled = serde_json::to_value(&data)?;
    let offers = rolled["bounty"]["offers"]
        .as_array()
        .ok_or("missing offers")?;
    assert_eq!(offers[0]["grade"], 2);
    assert_eq!(offers[1]["grade"], 1);
    assert_eq!(offers[0]["rarity_bonus_raised_grade"], false);
    assert_eq!(offers[1]["rarity_bonus_raised_grade"], true);
    assert_eq!(offers[2]["rarity_bonus_raised_grade"], false);

    let mut old_offers = rolled;
    old_offers["bounty"]["offers"][1]
        .as_object_mut()
        .ok_or("missing legacy offer")?
        .remove("rarity_bonus_raised_grade");
    let mut old: TaskBoardData = serde_json::from_value(old_offers)?;
    apply(
        &mut old,
        &mut balances,
        TaskBoardAction::SelectBounty { slot: 1 },
        &ctx,
    )
    .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        old.bounty
            .active
            .ok_or("missing selected legacy offer")?
            .rarity_bonus_raised_grade,
        None
    );

    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SetElite { enabled: true },
        &ctx,
    )
    .map_err(|error| format!("{error:?}"))?;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SetElite { enabled: false },
        &ctx,
    )
    .map_err(|error| format!("{error:?}"))?;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SelectBounty { slot: 1 },
        &ctx,
    )
    .map_err(|error| format!("{error:?}"))?;
    data = serde_json::from_value(serde_json::to_value(&data)?)?;
    apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)
        .map_err(|error| format!("{error:?}"))?;
    let mut saved = serde_json::to_value(&data)?;
    let active = saved["bounty"]["active"]
        .as_object_mut()
        .ok_or("missing active bounty")?;
    assert_eq!(
        active.remove("rarity_bonus_raised_grade"),
        Some(serde_json::Value::Bool(true))
    );
    let old: TaskBoardData = serde_json::from_value(saved)?;
    assert!(
        serde_json::to_value(old)?["bounty"]["active"]
            .get("rarity_bonus_raised_grade")
            .is_none()
    );
    Ok(())
}

#[test]
fn completed_bounty_requires_claim_before_reroll() -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| completed_bounty_reroll_scenario().map_err(|error| format!("{error:?}")))
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "completed bounty scenario panicked".to_owned())?
}

fn completed_bounty_reroll_scenario() -> Result<(), TaskBoardRefusal> {
    let catalogue = creatures();
    let mut ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    apply(&mut data, &mut balances, TaskBoardAction::OpenBounty, &ctx)?;
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::SelectBounty { slot: 0 },
        &ctx,
    )?;
    let selected = data
        .bounty
        .active
        .clone()
        .ok_or(TaskBoardRefusal::WrongState)?;
    for _ in 0..selected.required {
        apply(
            &mut data,
            &mut balances,
            TaskBoardAction::CreditKill {
                race: selected.race.clone(),
            },
            &ctx,
        )?;
    }
    assert_eq!(data.bounty.state, BountyStatus::Completed);

    let completed = data.clone();
    for tokens in [1, 0, MAX_REROLL_TOKENS, MAX_REROLL_TOKENS + 1] {
        ctx.reroll_tokens = tokens;
        assert_eq!(
            apply(
                &mut data,
                &mut balances,
                TaskBoardAction::RerollBounty,
                &ctx
            ),
            Err(TaskBoardRefusal::WrongState),
            "completed bounty with {tokens} reroll tokens"
        );
        assert_eq!(data, completed);
        assert_eq!(balances, TaskBoardBalances::default());
    }

    ctx.reroll_tokens = 1;
    let claim = apply(&mut data, &mut balances, TaskBoardAction::ClaimBounty, &ctx)?;
    assert_eq!(claim.experience, selected.experience);
    assert_eq!(balances.bounty_points, i64::from(selected.points));
    assert_eq!(
        (claim.reroll_tokens_granted, claim.reroll_tokens_spent),
        (1, 0)
    );
    assert_eq!(
        apply(&mut data, &mut balances, TaskBoardAction::ClaimBounty, &ctx),
        Err(TaskBoardRefusal::WrongState)
    );
    let reroll = apply(
        &mut data,
        &mut balances,
        TaskBoardAction::RerollBounty,
        &ctx,
    )?;
    assert_eq!(
        (reroll.reroll_tokens_granted, reroll.reroll_tokens_spent),
        (0, 1)
    );
    assert_eq!(data.bounty.state, BountyStatus::Selection);
    assert_eq!(balances.bounty_points, i64::from(selected.points));
    Ok(())
}

#[test]
fn weekly_master_draws_only_from_the_authored_master_pool() -> Result<(), TaskBoardRefusal> {
    // A five-star creature outside the Master table never becomes a Master kill task.
    let mut catalogue = creatures();
    catalogue.insert(
        0,
        TaskBoardCreature {
            race: "oteryn:creature.taskboard_test_outside_master".into(),
            bestiary_stars: 5,
            experience: 100,
            preyable: true,
            prey_exclusive: false,
        },
    );
    let pool: BTreeSet<&str> =
        include_str!("../../../../../content/quests/weekly-master-creatures.txt")
            .lines()
            .filter(|line| !line.starts_with('#'))
            .collect();
    let ctx = context(&catalogue);
    let mut data = TaskBoardData::default();
    let mut balances = TaskBoardBalances::default();
    apply(
        &mut data,
        &mut balances,
        TaskBoardAction::StartWeekly { difficulty: 3 },
        &ctx,
    )?;
    let board = data
        .weekly
        .as_ref()
        .ok_or(TaskBoardRefusal::MissingCatalogue)?;
    assert!(!board.kills.is_empty());
    assert!(
        board
            .kills
            .iter()
            .all(|task| pool.contains(task.race.as_str())),
        "{:?}",
        board.kills
    );
    Ok(())
}
