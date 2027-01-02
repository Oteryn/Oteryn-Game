//! The streak at the right of the reward wall and the part below its days.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{
    game_ui::parts::{HoverText, Symbol, arrow},
    local_art::Art,
};

/// The height of the two panels.
pub(super) const PANEL: f32 = 249.;

/// The column at the right after the arrow that leads to it.
pub(super) fn streak_panel(commands: &mut Commands, skin: &Skins, columns: Entity) -> Entity {
    let side = commands
        .spawn((sheet::named("reward_wall.side"), ChildOf(columns)))
        .id();
    let gap = commands
        .spawn((sheet::named("reward_wall.streak.arrow"), ChildOf(side)))
        .id();
    arrow(commands, gap, true);
    let streak = section(commands, skin, side);
    commands
        .entity(streak)
        .try_insert(Name::new("reward_wall.streak"))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.width = px(248.);
            node.min_height = px(PANEL);
        });
    centered(
        commands,
        skin,
        streak,
        local("Reward Streak Bonus", "Premia za serię"),
        false,
    );
    streak
}
/// The chance that the streak gives, step by step, and in words.
pub(super) fn streak_steps(commands: &mut Commands, skin: &Skins, parent: Entity, streak: u32) {
    let chance = oteryn_client_ui::daily_reward::streak_bonus_percent(streak);
    let steps = row(commands, parent);
    commands
        .entity(steps)
        .entry::<Node>()
        .and_modify(|mut node| node.column_gap = px(3.));
    for level in 1..=CYCLE_DAYS {
        let active = level <= chance;
        let step = commands
            .spawn((
                Name::new(format!("reward.streak.{level}")),
                sheet::styled_as("reward_wall.streak.step", Node::default()),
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
                HoverText(words::step(level, chance)),
                ChildOf(steps),
            ))
            .id();
        centered(commands, skin, step, &format!("{level}%"), active);
    }
    label(
        commands,
        skin,
        parent,
        &localized_format!(
            "Double weapon proficiency XP chance: {}%",
            "Szansa na podwójne doświadczenie w posługiwaniu się bronią: {}%",
            chance
        ),
    );
}
/// What the server said last and what the player can do now.
pub(super) fn state_lines(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    panel: &DailyRewardPanel,
) {
    if !panel.selected {
        label(
            commands,
            skin,
            parent,
            local(
                "Daily rewards are unavailable in this session.",
                "Nagrody dzienne są niedostępne w tej sesji.",
            ),
        );
    }
    // The wall that is already shown stays as tall while the server is asked.
    if panel.pending && panel.wall.is_none() {
        label(
            commands,
            skin,
            parent,
            local("Waiting for the server…", "Oczekiwanie na serwer…"),
        );
    }
    if let Some(feedback) = panel.feedback
        && (panel.wall.is_none() || !crate::bevy_shell::game_ui::shared::says_waiting(feedback))
    {
        label(commands, skin, parent, feedback);
    }
    if let Some(access) = panel.access {
        let tokens = localized_format!(
            "Instant Reward Access tokens: {}",
            "Żetony zdalnego odbioru: {}",
            access.instant_access_tokens
        );
        let file = "images/instant-reward-access-icon.png";
        pictures::resource(commands, skin, parent, (file, &tokens), words::tokens());
    }
    if panel.access_selected
        && panel.access.is_none()
        && panel.wall.is_some_and(|wall| wall.claimed)
    {
        label(
            commands,
            skin,
            parent,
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
            parent,
            local(
                "Collect unavailable. Use a reward shrine to collect your daily reward.",
                "Użyj kapliczki nagród, aby odebrać nagrodę dzienną.",
            ),
        );
    }
}
/// The part below the days: the way to a Premium account, a line and the place for the reward.
pub(super) fn lower_part(
    commands: &mut Commands,
    skin: &Skins,
    body: Entity,
    (selected, premium): (bool, Option<bool>),
    control: Control,
) -> Entity {
    let lower = commands
        .spawn((sheet::named("reward_wall.lower"), ChildOf(body)))
        .id();
    let side = commands
        .spawn((
            sheet::named("reward_wall.premium_box"),
            sheet::border_color("reward_wall.premium_box"),
            ChildOf(lower),
        ))
        .id();
    let offers = Control {
        kind: Kind::Offers("Premium"),
        ..control
    };
    let caption = local("Premium offers", "Oferty premium");
    // A Premium player has nothing to buy here.
    let has = premium == Some(true);
    let offers = button(commands, skin, side, offers, caption, selected && !has);
    let picture = if has {
        Art::new("images/dailyreward/icon-have-premium.png", 92, 19)
    } else {
        Art::new("images/dailyreward/icon-get-premium.png", 107, 19)
    };
    commands
        .entity(offers)
        .try_insert((
            Name::new("reward_wall.premium_offers"),
            Symbol {
                pictures: [picture; 2],
                size: [128., 37.],
                hover: caption.to_owned(),
            },
        ))
        .entry::<Node>()
        .and_modify(|mut node| node.height = px(37.));
    label(
        commands,
        skin,
        side,
        if has {
            local(
                "Great! You benefit from the best possible rewards and bonuses due to your premium status.",
                "Świetnie! Dzięki kontu premium otrzymujesz najlepsze nagrody i premie.",
            )
        } else {
            local(
                "With a Premium account, you would benefit from even better rewards and bonuses.",
                "Konto premium daje jeszcze lepsze nagrody i premie.",
            )
        },
    );
    commands
        .spawn((sheet::named("reward_wall.detail"), ChildOf(lower)))
        .id()
}
