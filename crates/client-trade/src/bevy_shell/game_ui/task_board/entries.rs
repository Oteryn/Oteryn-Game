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

/// The rows of the board's settings: `always` keeps a button that waits in its place.
pub fn setup(rows: &mut Vec<Entry>, text: impl Into<String>, action: Option<Kind>, always: bool) {
    place(rows, Place::Setup, text, action);
    if let Some(row) = rows.last_mut() {
        row.button |= always;
    }
}

fn daily_claim(rows: &mut Vec<Entry>, panel: &TaskBoardPanel) {
    use model::DailyBountyClaim;
    let (text, action) = match panel.daily_bounty_claim() {
        DailyBountyClaim::Unavailable => {
            (tr!("Daily token claim unavailable in this session"), None)
        }
        DailyBountyClaim::Unknown => (
            tr!("Daily token claim status is unknown; refresh the Task Board"),
            None,
        ),
        DailyBountyClaim::AtTokenCap => (
            tr!("Daily token claim unavailable: reroll token limit reached"),
            None,
        ),
        DailyBountyClaim::AlreadyClaimed => (
            tr!("The daily reroll token is unavailable until the World resets"),
            None,
        ),
        DailyBountyClaim::Available => (
            tr!("Claim daily reroll token"),
            Some(Kind::ClaimDailyBountyToken),
        ),
    };
    setup(rows, text, action, false);
    if panel.can_replace_oldest_bounty_token() {
        let text = context_caption(
            "Replace the oldest reroll token with today's",
            "Zamień najstarszy żeton na dzisiejszy",
        );
        let replace = Kind::Extra(extras::Action::ReplaceOldestToken);
        setup(rows, text, Some(replace), false);
    }
}

/// What the player gets for the points, besides its name.
fn shop_words(offer: &model::task_board::full::ShopOffer) -> Option<String> {
    let text = model::shop_description(offer)?;
    Some(match offer.index {
        23 => context_caption(
            "Each purchase adds one promotion point to the Wheel of Destiny.",
            "Każdy zakup daje jeden punkt awansu do Koła Przeznaczenia.",
        )
        .into(),
        6..=9 => context_caption("A permanent mount.", "Wierzchowiec na stałe.").into(),
        10..=22 => {
            context_caption("A decoration for your house.", "Ozdoba do Twojego domu.").into()
        }
        1 | 2 | 4 | 5 => context_caption(
            "An addon; you need the outfit itself first.",
            "Dodatek; najpierw potrzebujesz samego stroju.",
        )
        .into(),
        _ => text,
    })
}

/// One creature of the bounty board with what it pays.
fn bounty_card(
    panel: &TaskBoardPanel,
    offer: &model::task_board::full::BountyOffer,
    (progress, elite): (u32, bool),
    bit: u8,
    button: Option<String>,
) -> Card {
    let mut lines: Vec<Line> = vec![
        lfmt!("{}/{} kills", progress, offer.required).into(),
        tr(model::rarity_name(offer.grade)).into(),
    ];
    if elite {
        lines.push(tr!("Elite").into());
    }
    let (bestiary, rarity) = bounty_marker_labels(panel, bit);
    if !bestiary.is_empty() {
        lines.push(tr!("Bestiary complete").into());
    }
    if !rarity.is_empty() {
        lines.push(tr!("Rarity bonus").into());
    }
    lines.push(lfmt!("Reward: {} XP", grouped(offer.experience)).into());
    let points = lfmt!("Bounty points: {}", offer.points);
    lines.push(Line::marked(points, Mark::after(pictures::BOUNTY_POINTS)));
    if offer.dust > 0 {
        let dust = format!("{}: {}", tr!("Dust (Premium)"), offer.dust);
        lines.push(Line::marked(dust, Mark::after(pictures::DUST)));
    }
    Card {
        title: race_name(&offer.race),
        picture: Picture::Creature(offer.race.clone()),
        lines,
        button,
        rarity: Some((offer.grade, !rarity.is_empty())),
        known: !bestiary.is_empty(),
        ..default()
    }
}

fn bounty_setup(rows: &mut Vec<Entry>, panel: &TaskBoardPanel, confirm: bool) {
    let Some(b) = panel.weekly.as_ref().map(|r| &r.bounty) else {
        return;
    };
    if panel.weekly_results_selected {
        let elite = model::displayed_bounty_elite(b);
        let can_toggle = can_toggle_elite(panel);
        let label = match elite {
            Some(true) => tr!("Elite: On"),
            Some(false) => tr!("Elite: Off"),
            None if can_toggle => tr!("Mixed offers — enable Elite for all"),
            None => tr!("Elite: Mixed offers"),
        };
        let toggle = can_toggle.then_some(Kind::Elite(elite != Some(true)));
        setup(rows, label, toggle, false);
        mark(rows, Mark::before(pictures::ELITE));
    }
    let tokens = lfmt!("Reroll Tokens: {} / {}", b.rerolls, model::REROLL_TOKEN_CAP);
    setup(rows, tokens, None, false);
    mark(rows, Mark::after(pictures::REROLLS));
    if b.rerolls >= model::REROLL_TOKEN_CAP {
        hover(rows, help::token_limit());
    }
    daily_claim(rows, panel);
    if unopened(b) {
        setup(rows, tr!("Open bounty"), Some(Kind::OpenBounty), false);
    }
    setup(
        rows,
        lfmt!(
            "Task Difficulty: {}",
            tr(model::difficulty_name(b.difficulty))
        ),
        Some(Kind::Open(Choices::Difficulty)),
        true,
    );
    hover(rows, help::difficulty(b.difficulty));
    for (level, (name, _)) in (0..).zip(model::DIFFICULTIES) {
        setup(rows, tr(name), Some(Kind::Difficulty(level)), false);
        hover(rows, help::difficulty(level));
    }
    if confirm {
        setup(rows, tr!("Reroll these tasks for 1 token?"), None, false);
        let yes = Some(Kind::ConfirmReroll);
        setup(rows, tr!("Confirm reroll (1 token)"), yes, false);
        setup(rows, tr!("Cancel"), Some(Kind::Cancel), false);
    } else {
        let reroll = (b.rerolls > 0).then_some(Kind::Reroll);
        setup(rows, tr!("Reroll (1 token)"), reroll, true);
    }
    let lists = context_caption("Preferred List", "Preferowane");
    setup(rows, lists, Some(Kind::Tab(Tab::Preferences)), false);
    place(rows, Place::Help, "", None);
    hover(rows, help::bounties());
}

fn bounty_entries(rows: &mut Vec<Entry>, panel: &TaskBoardPanel, confirm: bool) {
    bounty_setup(rows, panel, confirm);
    let Some(b) = panel.weekly.as_ref().map(|r| &r.bounty) else {
        return;
    };
    let mixed = model::displayed_bounty_elite(b).is_none();
    let done = completed(panel);
    let taken = || -> String {
        if done {
            tr!("Claim reward").into()
        } else {
            tr!("In progress").into()
        }
    };
    for (index, offer) in b.offers.iter().enumerate() {
        let active = usize::from(b.selected) == index + 1;
        let progress = if active { b.current } else { 0 };
        let state = match (active, done) {
            (true, true) => "Completed",
            (true, false) => "Active",
            (false, _) => "Available",
        };
        let bit = if active && b.active.as_ref() == Some(offer) {
            model::task_board::full::ACTIVE_BOUNTY_MARKER
        } else {
            1 << index
        };
        let (bestiary, rarity) = bounty_marker_labels(panel, bit);
        let text = format!(
            "{}: {}/{} | {} | {}{}{bestiary}{rarity}",
            model::creature_name(&offer.race),
            progress,
            offer.required,
            model::rarity_name(offer.grade),
            state,
            if mixed && offer.elite { " | Elite" } else { "" }
        );
        let button = if active {
            taken()
        } else {
            tr!("Select task").into()
        };
        let action = if active {
            done.then_some(Kind::Claim)
        } else if b.selected == 0 {
            u8::try_from(index).ok().map(Kind::Select)
        } else {
            None
        };
        let shown = (progress, offer.elite);
        let card = bounty_card(panel, offer, shown, bit, Some(button));
        place(rows, Place::Card(card), text, action);
    }
    if let Some(active) = &b.active
        && b.offers.get(usize::from(b.selected.saturating_sub(1))) != Some(active)
    {
        let bit = model::task_board::full::ACTIVE_BOUNTY_MARKER;
        let (bestiary, rarity) = bounty_marker_labels(panel, bit);
        let text = format!(
            "Active: {}: {}/{} | {} | {}{bestiary}{rarity}",
            model::creature_name(&active.race),
            b.current,
            active.required,
            model::rarity_name(active.grade),
            if done { "Completed" } else { "Active" }
        );
        let shown = (b.current, active.elite);
        let card = bounty_card(panel, active, shown, bit, Some(taken()));
        place(rows, Place::Card(card), text, done.then_some(Kind::Claim));
    }
}

/// The three places of a weekly panel that the Store unlocks.
fn locked_slots(rows: &mut Vec<Entry>) {
    let title = context_caption("3 locked slots", "3 zablokowane miejsca");
    let card = Card {
        title: title.into(),
        lines: vec![Line::marked("", Mark::before(pictures::STORE))],
        button: Some(context_caption("Unlock permanently", "Odblokuj na stałe").into()),
        ..default()
    };
    place(rows, Place::Card(card), title, Some(Kind::Store));
}

fn weekly_entries(rows: &mut Vec<Entry>, panel: &TaskBoardPanel) {
    let Some(r) = &panel.weekly else {
        return;
    };
    let w = &r.weekly;
    // The board asks for the difficulty first.
    if !w.started {
        let select = context_caption(
            "Select the difficulty for your next tasks.",
            "Wybierz trudność następnych zadań.",
        );
        entry(rows, select, None);
        for (level, (name, _)) in (0..).zip(model::DIFFICULTIES) {
            let text = lfmt!("Start weekly: {}", tr(name));
            let start = Kind::Extra(extras::Action::Start(level));
            place(rows, Place::Choice, text, Some(start));
            hover(rows, help::difficulty(level));
        }
    }
    let locked = w.started && !w.expanded;
    if !w.kills.is_empty() {
        place(rows, Place::Heading, tr!("Kill Tasks"), None);
    }
    for (index, task) in w.kills.iter().enumerate() {
        let any = task.race.is_empty();
        let known = !any && panel.markers.weekly_bestiary & (1 << index) != 0;
        let name = if any {
            tr!("Any creature").into()
        } else {
            model::creature_name(&task.race)
        };
        let bestiary = if known { " | Bestiary complete" } else { "" };
        let kills = lfmt!("{}/{} kills", task.current, task.required);
        let mut lines: Vec<Line> = vec![if task.current >= task.required {
            Line::marked(kills, Mark::before(pictures::CHECK))
        } else {
            kills.into()
        }];
        if known {
            lines.push(tr!("Bestiary complete").into());
        }
        let card = Card {
            title: if any {
                name.clone()
            } else {
                race_name(&task.race)
            },
            picture: if any {
                Picture::Local(pictures::ANY_CREATURE, Box::new(Picture::Unknown))
            } else {
                Picture::Creature(task.race.clone())
            },
            lines,
            known,
            ..default()
        };
        let text = format!("{name}: {}/{}{bestiary}", task.current, task.required);
        place(rows, Place::Card(card), text, None);
    }
    if locked && !w.kills.is_empty() {
        locked_slots(rows);
    }
    if !w.deliveries.is_empty() {
        place(rows, Place::Heading, tr!("Delivery Tasks"), None);
    }
    for (slot, task) in (0..).zip(&w.deliveries) {
        let count = lfmt!("{}/{} items", task.current, task.required);
        let mut lines: Vec<Line> = vec![if task.delivered {
            Line::marked(count, Mark::before(pictures::CHECK))
        } else {
            count.into()
        }];
        if task.delivered {
            lines.push(tr!("Delivered").into());
        }
        // Without the shared item numbers the reply names a donor item, which has no picture here.
        let appearance = panel
            .daily_bounty_selected
            .then_some(task.item)
            .and_then(crate::play::PlayLink::definition_appearance);
        let card = Card {
            title: lfmt!("Item {}", task.item),
            picture: appearance.map_or(Picture::Unknown, |appearance| Picture::Item {
                appearance,
                count: task.required,
            }),
            lines,
            button: (!task.delivered).then(|| tr!("Deliver").into()),
            ..default()
        };
        let text = format!(
            "Item {}: {}/{}{}",
            task.item,
            task.current,
            task.required,
            if task.delivered { " (delivered)" } else { "" },
        );
        let ready = !task.delivered && task.current >= task.required;
        place(
            rows,
            Place::Card(card),
            text,
            ready.then_some(Kind::Deliver(slot)),
        );
        if let Some(row) = rows.last_mut() {
            row.delivery_market =
                (panel.daily_bounty_selected && task.item != 0).then_some(task.item);
        }
    }
    if locked && !w.deliveries.is_empty() {
        locked_slots(rows);
    }
    if w.started {
        place(rows, Place::Progress(help::done(w).iter().sum()), "", None);
        hover(rows, help::progress(w));
    }
    // What the week has earned stands below its tasks.
    let head = lfmt!(
        "Week {} | Difficulty {} | Multiplier {}",
        r.period,
        tr(model::difficulty_name(w.difficulty)),
        w.multiplier
    );
    place(rows, Place::Setup, head, None);
    let rewards = lfmt!(
        "Kill XP: {} | Delivery XP: {} | Pending points: {} | Soulseals: {}",
        grouped(w.kill_experience),
        grouped(w.delivery_experience),
        grouped(w.pending_points),
        grouped(w.pending_soulseals)
    );
    place(rows, Place::Setup, rewards, None);
    if w.started {
        hover(rows, help::points(w));
    }
    place(rows, Place::Help, "", None);
    hover(rows, help::soulseals());
    if let Some(results) = &r.weekly_results {
        entry(rows, weekly_results::summary(results), None);
    }
}

fn talisman_entries(rows: &mut Vec<Entry>, r: &model::task_board::full::Reply) {
    place(rows, Place::Talisman, tr!("Bounty Talisman"), None);
    let seller = tr!("Jewellers sell Bounty Talismans for 5,000 gold.");
    place(rows, Place::Talisman, seller, None);
    let points = lfmt!("Bounty points: {}", grouped(r.bounty_points));
    place(rows, Place::Talisman, points, None);
    mark(rows, Mark::after(pictures::BOUNTY_POINTS));
    place(rows, Place::TalismanHelp, "", None);
    hover(rows, help::talisman());
    let names = [
        ("Damage", tr!("Damage")),
        ("Life leech", tr!("Life leech")),
        ("Loot", tr!("Loot")),
        ("Bestiary", tr!("Bestiary")),
    ];
    let paths = r.talisman.iter().zip(names).zip(pictures::TALISMAN);
    for (path, ((value, (name, title)), symbol)) in (0..).zip(paths) {
        // The reply carries hundredths of one percent (300 is 3.00%).
        let percent = |bonus: u16| format!("{}.{:02}%", bonus / 100, bonus % 100);
        let bonus = percent(value.bonus);
        let open = value.level < model::talisman::MAX_LEVEL;
        let card = Card {
            title: title.into(),
            picture: Picture::Local(symbol, Box::default()),
            lines: vec![
                lfmt!("Level {}", value.level).into(),
                lfmt!("Bonus: {}", bonus).into(),
            ],
            button: Some(if open {
                let next = model::talisman::bonus(path, value.level + 1);
                let upgrade = context_caption("Upgrade to", "Ulepsz do");
                format!("{upgrade} {}", percent(next))
            } else {
                "MAX".into()
            }),
            cost: open.then(|| grouped(value.next_cost.into())),
            talisman: true,
            ..default()
        };
        let text = format!(
            "Talisman {} ({name}): level {}, bonus {bonus}, next cost {}",
            path + 1,
            value.level,
            value.next_cost
        );
        let payable = open && r.bounty_points >= u64::from(value.next_cost);
        let action = payable.then_some(Kind::UpgradeTalisman(path));
        place(rows, Place::Card(card), text, action);
    }
}

fn shop_entries(rows: &mut Vec<Entry>, r: &model::task_board::full::Reply) {
    let balance = lfmt!(
        "Points: {} | Bounty points: {} | Soulseals: {}",
        grouped(r.points),
        grouped(r.bounty_points),
        grouped(r.soulseals)
    );
    entry(rows, balance, None);
    for offer in &r.shop {
        let price = u64::from(offer.price);
        let affordable = r.points >= price;
        let cost = lfmt!("{} task points", grouped(price));
        let mut lines = vec![Line::marked(cost, Mark::after(pictures::TASK_POINTS))];
        if offer.bought {
            let check = Mark::before(pictures::CHECK);
            lines.push(Line::marked(tr!("Already owned"), check));
        } else if !affordable {
            lines.push(lfmt!("{} points short", grouped(price - r.points)).into());
        }
        if let Some(bought) = offer.promotions_bought() {
            let caption = context_caption("Bought", "Kupione");
            lines.push(format!("{caption}: {bought}/50").into());
        }
        let card = Card {
            title: model::shop_offer_name(offer),
            picture: match offer.kind {
                1 | 2 => Picture::Look(offer.primary),
                0 | 3 => Picture::item_key(&format!("oteryn:item.tibia.i{}", offer.primary), 1),
                4 => Picture::Local(pictures::PROMOTION, Box::default()),
                _ => Picture::None,
            },
            lines,
            button: Some(tr!("Buy").into()),
            reward: Some(offer.kind),
            ..default()
        };
        let buy = (!offer.bought && affordable).then_some(Kind::Buy(offer.index));
        let text = model::shop_offer_text(offer, r.points);
        place(rows, Place::Card(card), text, buy);
        if let Some(words) = shop_words(offer) {
            hover(rows, words);
        }
    }
}

pub fn entries(panel: &TaskBoardPanel, tab: Tab, confirm: bool) -> Vec<Entry> {
    if matches!(tab, Tab::Preferences | Tab::Soulseals) {
        return extras::entries(panel, tab);
    }
    let mut rows = Vec::new();
    let Some(r) = &panel.weekly else {
        entry(&mut rows, tr!("Refresh to load the Task Board"), None);
        if tab == Tab::Bounty {
            daily_claim(&mut rows, panel);
        }
        return rows;
    };
    match tab {
        Tab::Bounty => {
            bounty_entries(&mut rows, panel, confirm);
            talisman_entries(&mut rows, r);
        }
        Tab::Weekly => weekly_entries(&mut rows, panel),
        Tab::Shop => shop_entries(&mut rows, r),
        Tab::Preferences | Tab::Soulseals => {}
    }
    rows
}
