//! What the next death costs and what the promotion saves, in the server's numbers.
use super::{super::*, Promotion, Rules, wrapped};
use crate::bevy_shell::ui::sheet;
use oteryn_client_runtime::cyclopedia_character::{
    blessings_dialog::Snapshot,
    protection::{Consumption, Scenario},
};

/// The line of this rule.
#[derive(Component)]
pub struct Rule(pub usize);
#[derive(Component)]
pub struct PromotionText;

pub(super) fn spawn_promotion(commands: &mut Commands, skins: &Skins, part: Entity) {
    commands
        .entity(part)
        .try_insert((
            Name::new("blessings.promotion"),
            Promotion,
            super::history::Page::Promotion,
        ))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.display = Display::None;
            node.min_height = px(74.);
            node.flex_shrink = 0.;
            node.justify_content = JustifyContent::Center;
        });
    wrapped(commands, skins, part, "", PromotionText);
}

pub(super) fn spawn_rules(commands: &mut Commands, skins: &Skins, parent: Entity) {
    let list = commands
        .spawn((
            Rules,
            sheet::styled(
                "blessings.rules",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    for (index, rule) in general().into_iter().enumerate() {
        let row = commands
            .spawn((
                sheet::styled(
                    "blessings.rules.row",
                    Node {
                        width: percent(100.),
                        ..default()
                    },
                ),
                ChildOf(list),
            ))
            .id();
        commands.spawn((
            source::text("\u{2022}", source::font(skins.font.clone(), false)),
            sheet::styled(
                "blessings.rules.bullet",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(row),
        ));
        commands
            .spawn((
                Rule(index),
                source::text(rule, source::font(skins.font.clone(), false)),
                sheet::styled(
                    "blessings.rules.text",
                    Node {
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        ..default()
                    },
                ),
                ChildOf(row),
            ))
            .try_insert(TextLayout::default());
    }
}

/// The rules that hold for every character, until the server tells the numbers of this one.
fn general() -> [&'static str; 4] {
    [
        oteryn_client_ui::tr!(
            "Regular blessings and promotion reduce experience loss. Skill and magic progress are preserved on death."
        ),
        oteryn_client_ui::tr!(
            "Five or more regular blessings protect equipment and containers; red or black skulls override this protection."
        ),
        twist(),
        oteryn_client_ui::tr!("The server has not sent the exact losses of your next death."),
    ]
}
fn twist() -> &'static str {
    oteryn_client_ui::tr!(
        "Twist of Fate protects regular blessings on qualifying PvP deaths, rather than adding regular death-loss protection."
    )
}

/// What the death takes besides experience and items, behind the line of its chances.
fn used_up(mut line: String, death: &Scenario, regular: u8) -> String {
    let blessings = match death.consumption {
        Consumption::Regular if regular > 0 => {
            Some(oteryn_client_ui::tr!("You lose your regular blessings."))
        }
        Consumption::Twist => Some(oteryn_client_ui::tr!("You lose your Twist of Fate.")),
        Consumption::Regular | Consumption::Keep => None,
    };
    let amulet = death
        .amulet_consumed
        .then(|| oteryn_client_ui::tr!("You lose your Amulet of Loss."));
    for lost in blessings.into_iter().chain(amulet) {
        line.push(' ');
        line.push_str(lost);
    }
    line
}

fn numbers(details: &Snapshot) -> [String; 4] {
    let pve = details.forecast.pve;
    let regular = details.forecast.regular_blessings;
    [
        oteryn_client_ui::lfmt!(
            "Death by a creature: you lose {} experience points, {}% less thanks to blessings and promotion.",
            pve.experience_lost,
            details.experience_protection_percent
        ),
        used_up(
            oteryn_client_ui::lfmt!(
                "Death by a creature: {}% chance to lose your container, {}% for each worn item.",
                share(pve.container_per_mille),
                share(pve.equipment_per_mille)
            ),
            &pve,
            regular,
        ),
        details.forecast.pvp.map_or_else(
            || twist().to_owned(),
            |pvp| {
                let line = oteryn_client_ui::lfmt!(
                    "Death by a player: you lose {} experience points; {}% chance to lose your container, {}% for each worn item.",
                    pvp.experience_lost,
                    share(pvp.container_per_mille),
                    share(pvp.equipment_per_mille)
                );
                used_up(line, &pvp, regular)
            },
        ),
        oteryn_client_ui::lfmt!(
            "Skill and magic progress is protected in {}%.",
            details.skill_protection_percent
        ),
    ]
}

/// Thousandths as per cent, with a fraction only where there is one.
fn share(per_mille: u16) -> String {
    let (whole, rest) = (per_mille / 10, per_mille % 10);
    if rest == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{rest}")
    }
}

pub(super) fn project(
    owner: NonSend<HostOwner>,
    mut rules: Query<(&Rule, &mut Text), Without<PromotionText>>,
    mut promotions: Query<&mut Text, With<PromotionText>>,
) {
    let panel = owner.play.as_ref().map(|play| play.link.blessings_panel());
    let details = panel.as_ref().and_then(|panel| panel.current_details());
    let lines = details.map_or_else(|| general().map(str::to_owned), numbers);
    for (rule, mut text) in &mut rules {
        if let Some(line) = lines.get(rule.0)
            && text.0 != *line
        {
            text.0.clone_from(line);
        }
    }
    let Some(details) = details else {
        return;
    };
    let line = if details.forecast.promotion_benefit {
        oteryn_client_ui::tr!(
            "Your character is promoted and has Premium status. You lose 30% less experience on death."
        )
    } else {
        oteryn_client_ui::tr!(
            "You have no promotion with Premium status, so it does not reduce your experience loss."
        )
    };
    for mut text in &mut promotions {
        if text.0 != line {
            line.clone_into(&mut text.0);
        }
    }
}

#[test]
fn the_line_of_a_death_names_everything_it_takes() {
    let death = |consumption, amulet_consumed| Scenario {
        experience_lost: 0,
        equipment_per_mille: 0,
        container_per_mille: 0,
        consumption,
        amulet_consumed,
    };
    for (lost, regular, line) in [
        (death(Consumption::Keep, false), 5, "Death."),
        (death(Consumption::Regular, false), 0, "Death."),
        (
            death(Consumption::Regular, true),
            5,
            "Death. You lose your regular blessings. You lose your Amulet of Loss.",
        ),
        (
            death(Consumption::Twist, false),
            5,
            "Death. You lose your Twist of Fate.",
        ),
    ] {
        assert_eq!(used_up("Death.".into(), &lost, regular), line);
    }
}
