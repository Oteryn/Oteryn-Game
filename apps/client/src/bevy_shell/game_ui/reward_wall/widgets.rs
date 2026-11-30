use super::*;
use bevy::{
    input_focus::tab_navigation::TabGroup, ui::InteractionDisabled, ui_widgets::ScrollArea,
};
use oteryn_client_ui::daily_reward::{
    CYCLE_DAYS, cycle_day, daily_reward::details::Tier, details_text,
};
use oteryn_client_ui_bevy as source;
pub(super) fn build(
    commands: &mut Commands,
    skin: &Skins,
    panel: &DailyRewardPanel,
    history: bool,
    help: Option<Help>,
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
            crate::bevy_shell::window_drag::DraggableDialog,
            source::frame(skin.frame.clone(), [4., 17., 4., 4.]),
            Node {
                width: px(760.),
                max_width: percent(95.),
                max_height: percent(95.),
                padding: UiRect {
                    top: px(24.),
                    bottom: px(10.),
                    left: px(12.),
                    right: px(12.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(6.),
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(window);
    source::dialog_caption(commands, window, "Daily Reward", skin.font.clone());
    if let Some(wall) = panel.wall {
        label(
            commands,
            skin,
            window,
            &format!(
                "Streak: {}    Jokers: {}    Day {} of {}{}",
                wall.streak,
                wall.jokers,
                cycle_day(wall.lane_day),
                CYCLE_DAYS,
                if wall.claimed { " — claimed" } else { "" }
            ),
        );
    }
    let clock = commands
        .spawn((
            ResetClock,
            source::text("", source::font(skin.font.clone(), false)),
        ))
        .id();
    commands.entity(window).add_child(clock);
    let tabs = row(commands, window);
    for (kind, text) in [
        (Kind::Wall, "Rewards"),
        (Kind::History, "History"),
        (Kind::Help(Help::RewardRules), "Reward rules"),
        (Kind::Help(Help::Jokers), "Jokers"),
        (Kind::Help(Help::Access), "Access"),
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
    let body = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("reward_wall", 0),
            Node {
                width: percent(100.),
                max_height: px(420.),
                min_height: px(0.),
                overflow: Overflow::scroll(),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                ..default()
            },
        ))
        .id();
    commands.entity(window).add_child(body);
    if let Some(kind) = help {
        label(commands, skin, body, &help_text(panel, kind));
    } else if history {
        if panel.details.is_some() {
            label(commands, skin, body, &details_text(panel));
        } else {
            label(
                commands,
                skin,
                body,
                "Refresh to load account/World history.",
            );
        }
    } else if let Some(details) = &panel.details {
        let lane = row(commands, body);
        for (index, day) in details
            .days
            .iter()
            .take(usize::from(CYCLE_DAYS))
            .enumerate()
        {
            let cell = commands
                .spawn((
                    DayCell,
                    Node {
                        width: px(96.),
                        flex_shrink: 0.,
                        flex_direction: FlexDirection::Column,
                        row_gap: px(4.),
                        padding: UiRect::all(px(4.)),
                        ..default()
                    },
                ))
                .id();
            commands.entity(lane).add_child(cell);
            let today = panel
                .wall
                .is_some_and(|wall| usize::from(cycle_day(wall.lane_day)) == index + 1);
            if today {
                commands
                    .entity(cell)
                    .insert(BackgroundColor(Color::srgb_u8(65, 65, 45)));
            }
            label(
                commands,
                skin,
                cell,
                &format!(
                    "Day {}{}",
                    index + 1,
                    if today {
                        if panel.wall.is_some_and(|wall| wall.claimed) {
                            " — claimed"
                        } else {
                            " — today"
                        }
                    } else {
                        ""
                    }
                ),
            );
            label(
                commands,
                skin,
                cell,
                &format!("Free: {}", tier_text(day.free)),
            );
            label(
                commands,
                skin,
                cell,
                &format!("Premium: {}", tier_text(day.premium)),
            );
        }
    } else {
        label(
            commands,
            skin,
            body,
            "Reward catalogue has not loaded. Refresh to request it.",
        );
    }
    if !panel.selected {
        label(
            commands,
            skin,
            window,
            "Daily rewards are unavailable in this session.",
        );
    }
    if panel.pending {
        label(commands, skin, window, "Waiting for the server…");
    }
    if let Some(feedback) = panel.feedback {
        label(commands, skin, window, feedback);
    }
    if let Some(access) = panel.access {
        label(
            commands,
            skin,
            window,
            &format!(
                "Instant Reward Access tokens: {}",
                access.instant_access_tokens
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
            "Collect unavailable. Open a reward shrine within reach, then refresh.",
        );
    }
    let actions = row(commands, window);
    button(
        commands,
        skin,
        actions,
        Control {
            kind: Kind::Collect,
            ..control
        },
        "Collect",
        collectable(panel),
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
            "Collect remotely (1 token)",
            panel.selected && !panel.pending && panel.remote_claim_available(),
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
        "Refresh",
        panel.selected && !panel.pending,
    );
    for (label, search) in [
        ("Premium offers", "Premium"),
        ("Instant reward offers", "Instant Reward"),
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
    button(commands, skin, actions, control, "Close", true);
    root
}
fn help_text(panel: &DailyRewardPanel, kind: Help) -> String {
    match kind {
        Help::RewardRules => {
            let mut text = String::from(
                "Rewards are fixed for each day. No item selection is required. Collect grants today's rewards; your account's Free or Premium tier is determined when you collect.\n",
            );
            if let (Some(wall), Some(details)) = (panel.wall, &panel.details) {
                let day = details.days[usize::from(cycle_day(wall.lane_day) - 1)];
                text.push_str(&format!(
                    "Day {}\nFree: {}\nPremium: {}",
                    cycle_day(wall.lane_day),
                    tier_text(day.free),
                    tier_text(day.premium)
                ));
            }
            text
        }
        Help::Jokers => {
            let mut text = match panel.wall {
                Some(wall) => format!("Available jokers: {}\n", wall.jokers),
                None => String::from("Refresh to load your joker balance.\n"),
            };
            text.push_str("When you collect, jokers are automatically spent to cover missed days if your balance covers the entire gap. Otherwise your streak and reward cycle restart at day 1. Viewing this wall does not spend jokers.\n");
            if let Some(details) = &panel.details {
                text.push_str("Joker spending in the loaded account/World claim history:\n");
                let mut found = false;
                for receipt in details
                    .history
                    .iter()
                    .flatten()
                    .filter(|r| r.jokers_spent > 0)
                {
                    found = true;
                    text.push_str(&format!(
                        "Day {}: {} joker(s) spent; streak {} — {}\n",
                        cycle_day(receipt.lane_day),
                        receipt.jokers_spent,
                        receipt.streak,
                        if receipt.own_character {
                            "this character"
                        } else {
                            "another account character"
                        }
                    ));
                }
                if !found {
                    text.push_str("No joker spending in the loaded claim history.\n");
                }
            } else {
                text.push_str("Refresh to load joker spending history.\n");
            }
            text
        }
        Help::Access => {
            let status = match panel.wall {
                Some(wall) if wall.claimed => "Today's reward has already been collected.",
                Some(wall) if wall.claim_enabled => "Shrine access is ready. Use Collect to claim.",
                _ => "Shrine access is not ready. Open a reward shrine, then use Refresh.",
            };
            let remote = if panel.remote_claim_available() {
                "You can spend one Instant Reward Access token to collect from here."
            } else if panel.access_selected {
                "Remote collection is currently unavailable."
            } else {
                "Portable Instant Reward Access is unavailable in this session."
            };
            format!(
                "To collect at a shrine, stand within reach of a reward shrine, open it, and stay nearby. You can browse rewards and history from anywhere.\n{status}\n{remote}"
            )
        }
    }
}
fn tier_text(tier: Tier) -> String {
    let mut parts = Vec::new();
    for (count, name) in [
        (tier.cosmetic_tokens, "Cosmetic Tokens"),
        (
            tier.prey_wildcards,
            if tier.prey_wildcards == 1 {
                "Prey Wildcard"
            } else {
                "Prey Wildcards"
            },
        ),
        (tier.temple_scrolls, "Temple Teleport Scroll"),
        (tier.bounty_tokens, "Bounty Reroll Token"),
    ] {
        if count > 0 {
            parts.push(format!("{count} {name}"));
        }
    }
    if tier.xp_percent > 0 {
        parts.push(format!(
            "{} minutes XP Boost {}%",
            tier.xp_minutes, tier.xp_percent
        ));
    }
    if parts.is_empty() {
        "No reward".into()
    } else {
        parts.join("\n")
    }
}
fn row(commands: &mut Commands, parent: Entity) -> Entity {
    let entity = commands
        .spawn(Node {
            width: percent(100.),
            column_gap: px(6.),
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
fn label(commands: &mut Commands, skin: &Skins, parent: Entity, text: &str) {
    let entity = commands
        .spawn(source::text(text, source::font(skin.font.clone(), false)))
        .insert((
            TextLayout::default(),
            Node {
                flex_basis: px(0.),
                flex_grow: 1.,
                min_width: px(0.),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
}
fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    text: &str,
    enabled: bool,
) {
    let width = if control.kind == Kind::CollectRemotely {
        164.
    } else {
        90.
    };
    let entity = commands
        .spawn((source::button(skin.buttons.clone(), width), control))
        .observe(activate)
        .id();
    if !enabled {
        commands.entity(entity).insert(InteractionDisabled);
    }
    let caption = commands
        .spawn(source::button_caption(text, skin.font.clone()))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
}
