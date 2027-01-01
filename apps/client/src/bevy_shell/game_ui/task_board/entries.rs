fn can_toggle_elite(panel: &TaskBoardPanel) -> bool {
    panel.open
        && panel.selected
        && panel.weekly_results_selected
        && !panel.pending
        && panel.weekly.as_ref().is_some_and(|reply| {
            let bounty = &reply.bounty;
            bounty.state < 2 && bounty.selected == 0 && bounty.active.is_none()
        })
}

fn bounty_marker_labels(panel: &TaskBoardPanel, bit: u8) -> (&'static str, &'static str) {
    let bestiary = if panel.markers.bounty_bestiary & bit != 0 {
        " | Bestiary complete"
    } else {
        ""
    };
    let rarity = if panel.markers.bounty_rarity_bonus & bit != 0 {
        " | Rarity bonus"
    } else {
        ""
    };
    (bestiary, rarity)
}

fn entries(panel: &TaskBoardPanel, tab: Tab, confirm: bool) -> Vec<Entry> {
    if matches!(tab, Tab::Preferences | Tab::Soulseals) { return extras::entries(panel, tab); }
    let mut rows = Vec::new();
    let daily_claim_entry = |rows: &mut Vec<Entry>| {
        use model::DailyBountyClaim;
        let (text, action) = match panel.daily_bounty_claim() {
            DailyBountyClaim::Unavailable => ("Daily token claim unavailable in this session", None),
            DailyBountyClaim::Unknown => (
                "Daily token claim status is unknown; refresh the Task Board",
                None,
            ),
            DailyBountyClaim::AtTokenCap => (
                "Daily token claim unavailable: reroll token limit reached",
                None,
            ),
            DailyBountyClaim::AlreadyClaimed => (
                "The daily reroll token is unavailable until the World resets",
                None,
            ),
            DailyBountyClaim::Available => (
                "Claim daily reroll token",
                Some(Kind::ClaimDailyBountyToken),
            ),
        };
        entry(rows, text, action);
        if panel.can_replace_oldest_bounty_token() {
            entry(
                rows,
                "Replace oldest reroll token with today's token",
                Some(Kind::Extra(extras::Action::ReplaceOldestToken)),
            );
        }
    };
    let Some(r) = &panel.weekly else {
        entry(&mut rows, "Refresh to load the Task Board", None);
        if tab == Tab::Bounty {
            daily_claim_entry(&mut rows);
        }
        return rows;
    };
    match tab {
        Tab::Bounty => {
            let b = &r.bounty;
            let elite = model::displayed_bounty_elite(b);
            if panel.weekly_results_selected {
                let can_toggle = can_toggle_elite(panel);
                let label = match elite {
                    Some(true) => "Elite: On",
                    Some(false) => "Elite: Off",
                    None if can_toggle => "Mixed offers — enable Elite for all",
                    None => "Elite: Mixed offers",
                };
                entry(
                    &mut rows,
                    label,
                    can_toggle.then_some(Kind::Elite(elite != Some(true))),
                );
            }
            entry(
                &mut rows,
                format!("Reroll Tokens: {} / {}", b.rerolls, model::REROLL_TOKEN_CAP),
                None,
            );
            daily_claim_entry(&mut rows);
            if unopened(b) {
                entry(&mut rows, "Open bounty", Some(Kind::OpenBounty));
            }
            for (index, offer) in b.offers.iter().enumerate() {
                let active = usize::from(b.selected) == index + 1;
                let progress = if active { b.current } else { 0 };
                let state = if active && completed(panel) {
                    "Completed"
                } else if active {
                    "Active"
                } else {
                    "Available"
                };
                let bit = if active && b.active.as_ref() == Some(offer) {
                    model::task_board::full::ACTIVE_BOUNTY_MARKER
                } else {
                    1 << index
                };
                let (bestiary, rarity) = bounty_marker_labels(panel, bit);
                entry(
                    &mut rows,
                    format!(
                        "{}: {}/{} | {} | {}{}{bestiary}{rarity}",
                        model::creature_name(&offer.race),
                        progress,
                        offer.required,
                        model::rarity_name(offer.grade),
                        state,
                        if elite.is_none() && offer.elite {
                            " | Elite"
                        } else {
                            ""
                        }
                    ),
                    if b.selected == 0 {
                        u8::try_from(index).ok().map(Kind::Select)
                    } else {
                        None
                    },
                );
            }
            if let Some(active) = &b.active
                && b.offers.get(usize::from(b.selected.saturating_sub(1))) != Some(active)
            {
                let (bestiary, rarity) =
                    bounty_marker_labels(panel, model::task_board::full::ACTIVE_BOUNTY_MARKER);
                entry(
                    &mut rows,
                    format!(
                        "Active: {}: {}/{} | {} | {}{bestiary}{rarity}",
                        model::creature_name(&active.race),
                        b.current,
                        active.required,
                        model::rarity_name(active.grade),
                        if completed(panel) {
                            "Completed"
                        } else {
                            "Active"
                        }
                    ),
                    None,
                );
            }
            entry(
                &mut rows,
                "Claim reward",
                completed(panel).then_some(Kind::Claim),
            );
            entry(
                &mut rows,
                format!("Task Difficulty: {}", model::difficulty_name(b.difficulty)),
                None,
            );
            for (i, (name, _)) in model::DIFFICULTIES.iter().enumerate() {
                entry(&mut rows, *name, Some(Kind::Difficulty(i as u8)));
            }
            if confirm {
                entry(&mut rows, "Reroll these tasks for 1 token?", None);
                entry(
                    &mut rows,
                    "Confirm reroll (1 token)",
                    Some(Kind::ConfirmReroll),
                );
                entry(&mut rows, "Cancel", Some(Kind::Cancel));
            } else {
                entry(
                    &mut rows,
                    "Reroll (1 token)",
                    (b.rerolls > 0).then_some(Kind::Reroll),
                );
            }
        }
        Tab::Weekly => {
            let w = &r.weekly;
            entry(
                &mut rows,
                format!(
                    "Week {} | Difficulty {} | Multiplier {}",
                    r.period, w.difficulty, w.multiplier
                ),
                None,
            );
            entry(
                &mut rows,
                format!(
                    "Kill XP: {} | Delivery XP: {} | Pending points: {} | Soulseals: {}",
                    w.kill_experience, w.delivery_experience, w.pending_points, w.pending_soulseals
                ),
                None,
            );
            for (index, task) in w.kills.iter().enumerate() {
                let bestiary =
                    if !task.race.is_empty() && panel.markers.weekly_bestiary & (1 << index) != 0 {
                        " | Bestiary complete"
                    } else {
                        ""
                    };
                entry(
                    &mut rows,
                    format!(
                        "{}: {}/{}{bestiary}",
                        if task.race.is_empty() {
                            "Any creature".into()
                        } else {
                            model::creature_name(&task.race)
                        },
                        task.current,
                        task.required
                    ),
                    None,
                );
            }
            for (i, task) in w.deliveries.iter().enumerate() {
                rows.push(Entry {
                    text: format!(
                        "Item {}: {}/{}{}",
                        task.item,
                        task.current,
                        task.required,
                        if task.delivered { " (delivered)" } else { "" },
                    ),
                    action: (!task.delivered && task.current >= task.required)
                        .then_some(Kind::Deliver(i as u8)),
                    delivery_market: (panel.daily_bounty_selected && task.item != 0)
                        .then_some(task.item),
                });
            }
            if !w.started {
                for (i, (name, _)) in model::DIFFICULTIES.iter().enumerate() {
                    entry(
                        &mut rows,
                        format!("Start weekly: {name}"),
                        Some(Kind::Start(i as u8)),
                    );
                }
            }
            if let Some(results) = &r.weekly_results {
                entry(&mut rows, weekly_results::summary(results), None);
            }
        }
        Tab::Preferences | Tab::Soulseals => {}
        Tab::Talisman => {
            entry(
                &mut rows,
                format!("Bounty points: {}", r.bounty_points),
                None,
            );
            entry(
                &mut rows,
                "Jewellers sell Bounty Talismans for 5,000 gold.",
                None,
            );
            for (path, (value, name)) in r
                .talisman
                .iter()
                .zip(["Damage", "Life leech", "Loot", "Bestiary"])
                .enumerate()
            {
                entry(
                    &mut rows,
                    format!(
                        "Talisman {} ({name}): level {}, bonus {}.{:02}%, next cost {}",
                        path + 1,
                        value.level,
                        // The reply carries hundredths of one percent (300 is 3.00%).
                        value.bonus / 100,
                        value.bonus % 100,
                        value.next_cost
                    ),
                    None,
                );
                if value.level < model::talisman::MAX_LEVEL {
                    entry(
                        &mut rows,
                        format!("Upgrade {name} ({} bounty points)", value.next_cost),
                        u8::try_from(path).ok().map(Kind::UpgradeTalisman),
                    );
                }
            }
        }
        Tab::Shop => {
            entry(
                &mut rows,
                format!(
                    "Points: {} | Bounty points: {} | Soulseals: {}",
                    r.points, r.bounty_points, r.soulseals
                ),
                None,
            );
            for offer in &r.shop {
                entry(
                    &mut rows,
                    model::shop_offer_text(offer, r.points),
                    (!offer.bought).then_some(Kind::Buy(offer.index)),
                );
                if let Some(description) = model::shop_description(offer) {
                    entry(&mut rows, description, None);
                }
            }
        }
    }
    rows
}
