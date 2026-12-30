use super::super::{
    otui,
    parts::{LocalPicture, Picture, picture},
};
use super::*;
use crate::bevy_shell::local_art::skin::ButtonColor;
use bevy::{
    input_focus::tab_navigation::TabGroup, ui::InteractionDisabled, ui_widgets::ScrollArea,
};
use oteryn_client_ui::daily_reward::{
    CYCLE_DAYS, cycle_day, daily_reward::details::Tier, details_text, streak_bonus_text,
};
use oteryn_client_ui_bevy as source;
fn polish() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}
macro_rules! localized_format {
    ($en:literal, $pl:literal $(, $arg:expr)* $(,)?) => {
        if polish() { format!($pl $(, $arg)*) } else { format!($en $(, $arg)*) }
    };
}

fn local(en: &'static str, pl: &'static str) -> &'static str {
    if polish() { pl } else { en }
}

fn history_text(panel: &DailyRewardPanel) -> String {
    let text = details_text(panel);
    if !polish() {
        return text;
    }
    let mut translated = String::new();
    if let Some(wall) = panel.wall {
        let prefix = streak_bonus_text(wall.streak);
        translated.push_str(&bonus(wall.streak));
        translated.push_str(text.strip_prefix(&prefix).unwrap_or(&text));
    } else {
        translated = text;
    }
    translated
        .replace(
            "Recent account/World history (latest 30 durable receipts)",
            "Historia konta na tym świecie (ostatnie 30 odbiorów)",
        )
        .replace("No recorded claims", "Brak odebranych nagród")
        .replace(": day ", ": dzień ")
        .replace(", streak ", ", seria ")
        .replace(", jokers spent ", ", zużyte jokery: ")
        .replace("this character", "ta postać")
        .replace("another account character", "inna postać na koncie")
}

fn bonus(streak: u32) -> String {
    if !polish() {
        return streak_bonus_text(streak);
    }
    let chance = oteryn_client_ui::daily_reward::streak_bonus_percent(streak);
    format!(
        "Premia za serię\nSzansa na podwójne doświadczenie w posługiwaniu się bronią wynosi {chance}%. Odbieraj nagrodę raz między kolejnymi zapisami serwera, aby zwiększyć szansę do 7%.\n"
    )
}

pub(super) fn build(
    commands: &mut Commands,
    skin: &Skins,
    panel: &DailyRewardPanel,
    history: bool,
    help: Option<Help>,
    (preview, asking): (Option<u8>, bool),
    control: Control,
) -> Entity {
    let root = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("reward_wall"),
            Name::new("reward_wall"),
            GlobalZIndex(166),
            TabGroup {
                order: 2,
                modal: true,
            },
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .id();
    let window = commands
        .spawn((
            Name::new("reward_wall.window"),
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::install::dialog_frame(skin.frame.clone()),
            Node {
                width: px(super::super::otui::REWARDWALL[0]),
                height: px(super::super::otui::REWARDWALL[1]),
                max_width: percent(95.),
                max_height: percent(95.),
                padding: UiRect {
                    top: px(29.),
                    bottom: px(16.),
                    left: px(otui::REWARD_PADDING),
                    right: px(otui::REWARD_PADDING),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(window);
    source::dialog_caption(
        commands,
        window,
        local("Daily Reward", "Nagrody dzienne"),
        skin.font.clone(),
    );
    let scroll = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("reward_wall", 0),
            Node {
                width: percent(100.),
                flex_basis: px(0.),
                flex_grow: 1.,
                min_height: px(0.),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                ..default()
            },
        ))
        .id();
    commands.entity(window).add_child(scroll);
    // The days and the texts at the left, the streak in a narrow column at the right.
    let columns = commands
        .spawn((
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_wrap: FlexWrap::Wrap,
                column_gap: px(10.),
                row_gap: px(5.),
                ..default()
            },
            ChildOf(scroll),
        ))
        .id();
    let body = commands
        .spawn((
            Node {
                flex_grow: 1.,
                // Seven days with their gaps; the streak goes below them in a narrower window.
                flex_basis: px(CYCLE_DAYS as f32 * (otui::REWARD_CELL + otui::REWARD_GAP)),
                min_width: px(0.),
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
            ChildOf(columns),
        ))
        .id();
    let summary = section(commands, skin, columns);
    commands
        .entity(summary)
        .try_insert(Name::new("reward_wall.streak"))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.width = px(248.);
            node.padding.top = px(15.);
        });
    let summary = pictures::summary(commands, skin, summary, panel.wall.map(|wall| wall.streak));
    if let Some(wall) = panel.wall {
        label(
            commands,
            skin,
            summary,
            &localized_format!(
                "Streak: {}    Jokers: {}    Day {} of {}{}",
                "Seria: {}    Jokery: {}    Dzień {} z {}{}",
                wall.streak,
                wall.jokers,
                cycle_day(wall.lane_day),
                CYCLE_DAYS,
                if wall.claimed {
                    local(" — claimed", " — odebrano")
                } else {
                    ""
                }
            ),
        );
    }
    let clock = commands
        .spawn((
            ResetClock,
            source::text("", source::font(skin.font.clone(), false)),
        ))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(summary).add_child(clock);
    if let Some(kind) = help {
        label(commands, skin, body, &help_text(panel, kind));
    } else if history {
        let text = history_text(panel);
        if !text.is_empty() {
            label(commands, skin, body, &text);
        }
        if panel.details.is_none() {
            label(
                commands,
                skin,
                body,
                local(
                    "Refresh to load account/World history.",
                    "Odśwież, aby wczytać historię konta na tym świecie.",
                ),
            );
        }
    } else if let Some(details) = &panel.details {
        let today = panel.wall.map(|wall| cycle_day(wall.lane_day));
        let selected = preview.or(today).unwrap_or(1);
        let group = section(commands, skin, body);
        commands
            .entity(group)
            .try_insert(Name::new("reward_wall.days"));
        centered(
            commands,
            skin,
            group,
            local(
                "Daily rewards · Free / Premium",
                "Nagrody dzienne · Darmowe / Premium",
            ),
            false,
        );
        let strip = row(commands, group);
        for (index, day) in details
            .days
            .iter()
            .take(usize::from(CYCLE_DAYS))
            .enumerate()
        {
            let number = index as u8 + 1;
            let column = commands
                .spawn(Node {
                    width: px(otui::REWARD_CELL),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(2.),
                    ..default()
                })
                .id();
            commands.entity(strip).add_child(column);
            let caption = localized_format!("Day {}", "Dzień {}", number);
            let stage = panel
                .wall
                .map(|wall| pictures::Stage::of(number, cycle_day(wall.lane_day), wall.claimed));
            let stage = (stage, today == Some(number));
            pictures::day(commands, skin, column, (number, &caption), stage);
            for premium in [false, true] {
                let tier = if premium { day.premium } else { day.free };
                let tile = commands
                    .spawn((
                        bevy::ui_widgets::Button,
                        Control {
                            kind: Kind::Preview(number),
                            ..control
                        },
                        Name::new(format!(
                            "reward_wall.{}.{}",
                            if premium { "premium" } else { "free" },
                            number
                        )),
                        Node {
                            width: percent(100.),
                            height: px(otui::REWARD_TIER),
                            min_width: px(0.),
                            flex_direction: FlexDirection::Column,
                            justify_content: JustifyContent::SpaceEvenly,
                            align_items: AlignItems::Center,
                            border: px(1.).all(),
                            ..default()
                        },
                        BorderColor::all(if selected == number {
                            Color::srgb_u8(219, 180, 95)
                        } else {
                            Color::srgb_u8(18, 18, 18)
                        }),
                        BackgroundColor(if selected == number {
                            Color::srgb_u8(62, 58, 43)
                        } else {
                            Color::srgb_u8(36, 36, 36)
                        }),
                    ))
                    .observe(activate)
                    .id();
                if !premium {
                    commands.entity(tile).try_insert(DayCell);
                }
                commands.entity(column).add_child(tile);
                let (title, value) = compact_reward(tier);
                centered(commands, skin, tile, title, false);
                centered(commands, skin, tile, &value, premium);
            }
        }
        let again = today == Some(1) && panel.wall.is_some_and(|wall| wall.streak != 0);
        pictures::again(commands, skin, group, again);
        if let Some(day) = details.days.get(usize::from(selected.saturating_sub(1))) {
            let detail = section(commands, skin, body);
            reward_pictures(commands, skin, detail, day.premium);
            let status = if today == Some(selected) {
                if panel.wall.is_some_and(|w| w.claimed) {
                    local(" - claimed", " - odebrano")
                } else {
                    local(" - today", " - dziś")
                }
            } else {
                local(" - preview", " - podgląd")
            };
            centered(
                commands,
                skin,
                detail,
                &localized_format!("Day {}{}", "Dzień {}{}", selected, status),
                true,
            );
            label(
                commands,
                skin,
                detail,
                &localized_format!("Free: {}", "Darmowe: {}", tier_text(day.free)),
            );
            label(
                commands,
                skin,
                detail,
                &format!("Premium: {}", tier_text(day.premium)),
            );
        }
        if let Some(wall) = panel.wall {
            let streak = section(commands, skin, body);
            let chance = oteryn_client_ui::daily_reward::streak_bonus_percent(wall.streak);
            centered(
                commands,
                skin,
                streak,
                local("Reward Streak Bonus", "Premia za serię"),
                true,
            );
            let steps = row(commands, streak);
            for level in 1..=CYCLE_DAYS {
                let active = level <= chance;
                let step = commands
                    .spawn((
                        Name::new(format!("reward.streak.{level}")),
                        Node {
                            width: px(otui::REWARD_CELL),
                            height: px(otui::REWARD_TIER),
                            align_items: AlignItems::Center,
                            border: px(1.).all(),
                            ..default()
                        },
                        BorderColor::all(if active {
                            Color::srgb_u8(185, 149, 82)
                        } else {
                            Color::srgb_u8(19, 19, 19)
                        }),
                        BackgroundColor(if active {
                            Color::srgb_u8(65, 59, 44)
                        } else {
                            Color::srgb_u8(44, 44, 44)
                        }),
                    ))
                    .id();
                commands.entity(steps).add_child(step);
                centered(commands, skin, step, &format!("{level}%"), active);
            }
            centered(
                commands,
                skin,
                streak,
                &localized_format!(
                    "Double weapon proficiency XP chance: {}%",
                    "Szansa na podwójne doświadczenie w posługiwaniu się bronią: {}%",
                    chance
                ),
                false,
            );
        }
    } else {
        label(
            commands,
            skin,
            body,
            local(
                "Reward catalogue has not loaded. Refresh to request it.",
                "Nie wczytano listy nagród. Kliknij „Odśwież”, aby ją pobrać.",
            ),
        );
    }
    if !panel.selected {
        label(
            commands,
            skin,
            window,
            local(
                "Daily rewards are unavailable in this session.",
                "Nagrody dzienne są niedostępne w tej sesji.",
            ),
        );
    }
    if panel.pending {
        label(
            commands,
            skin,
            window,
            local("Waiting for the server…", "Oczekiwanie na serwer…"),
        );
    }
    if let Some(feedback) = panel.feedback {
        label(commands, skin, window, feedback);
    }
    if let Some(access) = panel.access {
        label(
            commands,
            skin,
            window,
            &localized_format!(
                "Instant Reward Access tokens: {}",
                "Żetony zdalnego odbioru: {}",
                access.instant_access_tokens
            ),
        );
    }
    if panel.access_selected
        && panel.access.is_none()
        && panel.wall.is_some_and(|wall| wall.claimed)
    {
        label(
            commands,
            skin,
            window,
            local(
                "Instant Reward Access token balance pending. Refresh to check.",
                "Odśwież, aby sprawdzić liczbę żetonów zdalnego odbioru.",
            ),
        );
    }
    if !panel.remote_claim_available()
        && panel
            .wall
            .is_some_and(|wall| !wall.claimed && !wall.claim_enabled)
    {
        label(
            commands,
            skin,
            window,
            local(
                "Collect unavailable. Open a reward shrine within reach, then refresh.",
                "Podejdź do kapliczki nagród, otwórz ją i kliknij „Odśwież”.",
            ),
        );
    }
    if asking {
        question(commands, skin, window, control);
        return root;
    }
    let tabs = controls(commands, window, JustifyContent::Center);
    for (kind, text) in [
        (Kind::Wall, local("Rewards", "Nagrody")),
        (Kind::History, local("History", "Historia")),
        (
            Kind::Help(Help::RewardRules),
            local("Reward rules", "Zasady"),
        ),
        (Kind::Help(Help::Jokers), local("Jokers", "Jokery")),
        (Kind::Help(Help::Access), local("Access", "Dostęp")),
    ] {
        button(
            commands,
            skin,
            tabs,
            Control { kind, ..control },
            text,
            true,
        );
    }
    let actions = controls(commands, window, JustifyContent::FlexEnd);
    // The separator over the lowest line.
    commands
        .entity(actions)
        .try_insert((
            Name::new("reward_wall.footer"),
            BorderColor::all(Color::srgb_u8(33, 33, 33)),
        ))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.border = px(2.).top();
            node.padding = px(5.).top();
        });
    for (label, search) in [
        (local("Premium offers", "Oferty premium"), "Premium"),
        (
            local("Instant reward offers", "Oferty zdalnego odbioru"),
            "Instant Reward",
        ),
    ] {
        button(
            commands,
            skin,
            actions,
            Control {
                kind: Kind::Offers(search),
                ..control
            },
            label,
            panel.selected,
        );
    }
    commands.spawn((
        Node {
            flex_grow: 1.,
            ..default()
        },
        ChildOf(actions),
    ));
    button(
        commands,
        skin,
        actions,
        Control {
            kind: Kind::Collect,
            ..control
        },
        local("Collect", "Odbierz"),
        !preview_only(panel, preview) && collectable(panel),
    );
    if panel.access_selected {
        button(
            commands,
            skin,
            actions,
            Control {
                kind: Kind::CollectRemotely,
                ..control
            },
            local("Collect remotely (1 token)", "Odbierz zdalnie (1 żeton)"),
            !preview_only(panel, preview)
                && panel.selected
                && !panel.pending
                && panel.remote_claim_available(),
        );
    }
    button(
        commands,
        skin,
        actions,
        Control {
            kind: Kind::Refresh,
            ..control
        },
        local("Refresh", "Odśwież"),
        panel.selected && !panel.pending,
    );
    button(
        commands,
        skin,
        actions,
        control,
        local("Close", "Zamknij"),
        true,
    );
    root
}
/// `game_rewardwall.lua:1383`: the token is spent only after a yes.
fn question(commands: &mut Commands, skin: &Skins, window: Entity, control: Control) {
    centered(
        commands,
        skin,
        window,
        local(
            "Claiming this reward will use 1 Instant Reward Access. Continue?",
            "Odbiór tej nagrody zużyje 1 żeton zdalnego odbioru. Kontynuować?",
        ),
        true,
    );
    let answers = controls(commands, window, JustifyContent::Center);
    let yes = Control {
        kind: Kind::Spend,
        ..control
    };
    let yes = button(commands, skin, answers, yes, "OK", true);
    commands
        .entity(yes)
        .try_insert(super::super::window_focus::DefaultButton);
    let no = Control {
        kind: Kind::KeepToken,
        ..control
    };
    button(commands, skin, answers, no, local("Cancel", "Anuluj"), true);
}

fn help_text(panel: &DailyRewardPanel, kind: Help) -> String {
    match kind {
        Help::RewardRules => {
            let mut text = String::from(local(
                "Rewards are fixed for each day. No item selection is required. Collect grants today's rewards; your account's Free or Premium tier is determined when you collect.\n",
                "Każdy dzień ma ustalone nagrody. Nie musisz wybierać przedmiotów. Kliknij „Odbierz”. Rodzaj konta w chwili odbioru decyduje, które nagrody otrzymasz.\n",
            ));
            if let (Some(wall), Some(details)) = (panel.wall, &panel.details) {
                let day = details.days[usize::from(cycle_day(wall.lane_day) - 1)];
                text.push_str(&localized_format!(
                    "Day {}\nFree: {}\nPremium: {}",
                    "Dzień {}\nDarmowe: {}\nPremium: {}",
                    cycle_day(wall.lane_day),
                    tier_text(day.free),
                    tier_text(day.premium)
                ));
            }
            text
        }
        Help::Jokers => {
            let mut text = match panel.wall {
                Some(wall) => localized_format!(
                    "Available jokers: {}\n",
                    "Dostępne jokery: {}\n",
                    wall.jokers
                ),
                None => String::from(local(
                    "Refresh to load your joker balance.\n",
                    "Odśwież, aby sprawdzić liczbę jokerów.\n",
                )),
            };
            text.push_str(local("When you collect, jokers are automatically spent to cover missed days if your balance covers the entire gap. Otherwise your streak and reward cycle restart at day 1. Viewing this wall does not spend jokers.\n", "Podczas odbioru gra automatycznie zużywa jokery za pominięte dni. Jeśli nie wystarczy ich na całą przerwę, seria i cykl nagród zaczynają się od pierwszego dnia. Przeglądanie nagród nie zużywa jokerów.\n"));
            if let Some(details) = &panel.details {
                text.push_str(local(
                    "Joker spending in the loaded account/World claim history:\n",
                    "Zużycie jokerów na tym świecie według historii konta:\n",
                ));
                let mut found = false;
                for receipt in details
                    .history
                    .iter()
                    .flatten()
                    .filter(|r| r.jokers_spent > 0)
                {
                    found = true;
                    text.push_str(&localized_format!(
                        "Day {}: {} joker(s) spent; streak {} — {}\n",
                        "Dzień {}: zużyte jokery: {}, seria {} — {}\n",
                        cycle_day(receipt.lane_day),
                        receipt.jokers_spent,
                        receipt.streak,
                        if receipt.own_character {
                            local("this character", "ta postać")
                        } else {
                            local("another account character", "inna postać na koncie")
                        }
                    ));
                }
                if !found {
                    text.push_str(local(
                        "No joker spending in the loaded claim history.\n",
                        "W tej historii nie zużyto żadnego jokera.\n",
                    ));
                }
            } else {
                text.push_str(local(
                    "Refresh to load joker spending history.\n",
                    "Odśwież, aby wczytać historię zużycia jokerów.\n",
                ));
            }
            text
        }
        Help::Access => {
            let status = match panel.wall {
                Some(wall) if wall.claimed => local(
                    "Today's reward has already been collected.",
                    "Dzisiejszą nagrodę już odebrano.",
                ),
                Some(wall) if wall.claim_enabled => local(
                    "Shrine access is ready. Use Collect to claim.",
                    "Kapliczka jest dostępna. Kliknij „Odbierz”.",
                ),
                _ => local(
                    "Shrine access is not ready. Open a reward shrine, then use Refresh.",
                    "Otwórz kapliczkę nagród i kliknij „Odśwież”.",
                ),
            };
            let remote = if panel.remote_claim_available() {
                local(
                    "You can spend one Instant Reward Access token to collect from here.",
                    "Możesz odebrać nagrodę stąd za jeden żeton zdalnego odbioru.",
                )
            } else if panel.access_selected {
                local(
                    "Remote collection is currently unavailable.",
                    "Zdalny odbiór jest teraz niedostępny.",
                )
            } else {
                local(
                    "Portable Instant Reward Access is unavailable in this session.",
                    "Zdalny odbiór jest niedostępny w tej sesji.",
                )
            };
            localized_format!(
                "To collect at a shrine, stand within reach of a reward shrine, open it, and stay nearby. You can browse rewards and history from anywhere.\n{status}\n{remote}",
                "Podejdź do kapliczki nagród, otwórz ją i pozostań w pobliżu. Nagrody i historię możesz przeglądać z dowolnego miejsca.\n{status}\n{remote}"
            )
        }
    }
}
fn tier_text(tier: Tier) -> String {
    let mut parts = Vec::new();
    for (count, name) in [
        (
            tier.cosmetic_tokens,
            local("Cosmetic Tokens", "× żeton kosmetyczny"),
        ),
        (tier.prey_wildcards, local("Prey Wildcards", "× karta Prey")),
        (
            tier.temple_scrolls,
            local("Temple Teleport Scroll", "× zwój teleportacji do świątyni"),
        ),
        (
            tier.bounty_tokens,
            local("Bounty Reroll Token", "× żeton zmiany zlecenia"),
        ),
    ] {
        if count > 0 {
            parts.push(format!("{count} {name}"));
        }
    }
    if tier.xp_percent > 0 {
        parts.push(localized_format!(
            "{} minutes XP Boost {}%",
            "{} min premii do doświadczenia: {}%",
            tier.xp_minutes,
            tier.xp_percent
        ));
    }
    if parts.is_empty() {
        local("No reward", "Brak nagrody").into()
    } else {
        parts.join("\n")
    }
}
fn controls(commands: &mut Commands, parent: Entity, justify_content: JustifyContent) -> Entity {
    let entity = commands
        .spawn(Node {
            width: percent(100.),
            column_gap: px(5.),
            row_gap: px(4.),
            flex_wrap: FlexWrap::Wrap,
            justify_content,
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
fn row(commands: &mut Commands, parent: Entity) -> Entity {
    let entity = commands
        .spawn(Node {
            justify_content: JustifyContent::Center,
            width: percent(100.),
            column_gap: px(otui::REWARD_GAP),
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
// Keep the full server catalogue in the detail pane even when a day grants several items.
fn compact_reward(tier: Tier) -> (&'static str, String) {
    let mut parts = [
        (local("Tokens", "Żetony"), u32::from(tier.cosmetic_tokens)),
        ("Prey", u32::from(tier.prey_wildcards)),
        (local("Scroll", "Zwój"), u32::from(tier.temple_scrolls)),
        (local("Bounty", "Zlecenie"), u32::from(tier.bounty_tokens)),
        ("XP", u32::from(tier.xp_percent)),
    ]
    .into_iter()
    .filter(|(_, count)| *count > 0);
    let Some((name, amount)) = parts.next() else {
        return (local("None", "Brak"), String::from("-"));
    };
    let mut summary = if name == "XP" {
        format!("+{amount}%")
    } else {
        format!("×{amount}")
    };
    if parts.next().is_some() {
        summary.push_str(" +");
    }
    (name, summary)
}

/// The kinds of reward of the shown day, in the free corner of its text.
fn reward_pictures(commands: &mut Commands, skin: &Skins, parent: Entity, tier: Tier) {
    let corner = commands
        .spawn((
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                top: px(4.),
                right: px(4.),
                column_gap: px(4.),
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    for (count, file, side) in [
        (
            u32::from(tier.cosmetic_tokens),
            "images/dailyreward/icon-reward-cosmetic.png",
            32,
        ),
        (
            u32::from(tier.prey_wildcards),
            "images/dailyreward/icon-reward-wildcard.png",
            30,
        ),
        (
            u32::from(tier.temple_scrolls),
            "images/dailyreward/icon-reward-temple-teleport.png",
            30,
        ),
        (
            u32::from(tier.xp_percent),
            "images/dailyreward/icon-reward-xp-boost.png",
            30,
        ),
    ] {
        if count > 0 {
            let icon = LocalPicture::whole(file, side, side);
            let icon = Picture::Local(icon, Box::default());
            picture(commands, skin, corner, &icon, 32.);
        }
    }
}

fn section(commands: &mut Commands, skin: &Skins, parent: Entity) -> Entity {
    let group = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                padding: UiRect::axes(px(4.), px(5.)),
                row_gap: px(3.),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(group);
    group
}

fn centered(commands: &mut Commands, skin: &Skins, parent: Entity, text: &str, gold: bool) {
    let mut child = commands.spawn(source::text(text, source::font(skin.font.clone(), false)));
    child.try_insert((
        Pickable::IGNORE,
        TextLayout::justify(Justify::Center),
        Node {
            width: percent(100.),
            flex_shrink: 0.,
            ..default()
        },
    ));
    if gold {
        child.try_insert(TextColor(Color::srgb_u8(242, 205, 127)));
    }
    let id = child.id();
    commands.entity(parent).add_child(id);
}
fn label(commands: &mut Commands, skin: &Skins, parent: Entity, text: &str) {
    let entity = commands
        .spawn(source::text(text, source::font(skin.font.clone(), false)))
        .try_insert((
            TextLayout::default(),
            Node {
                min_width: px(0.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
}
fn button_width(kind: Kind) -> f32 {
    match kind {
        Kind::CollectRemotely => 184.,
        Kind::Offers("Premium") => 132.,
        Kind::Offers(_) => 162.,
        Kind::Close if polish() => 61.,
        Kind::Close => 43.,
        _ => 96.,
    }
}
fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    text: &str,
    enabled: bool,
) -> Entity {
    let width = button_width(control.kind);
    let entity = commands
        .spawn((source::button(skin.buttons.clone(), width), control))
        .observe(activate)
        .id();
    match control.kind {
        Kind::Collect | Kind::CollectRemotely => {
            commands.entity(entity).try_insert(ButtonColor::Green);
        }
        Kind::Offers(_) => {
            commands.entity(entity).try_insert(ButtonColor::Blue);
        }
        _ => {}
    }
    if !enabled {
        commands.entity(entity).try_insert(InteractionDisabled);
    }
    let caption = commands
        .spawn(source::button_caption(text, skin.font.clone()))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
    entity
}
