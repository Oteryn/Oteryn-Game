//! Layout and confirmed party values for the compact docked report.
use super::*;
use crate::bevy_shell::ui::sheet;

pub(super) fn party(
    panel: &oteryn_client_ui::analyser::Panel,
    polish: bool,
) -> Vec<(&'static str, String)> {
    use oteryn_client_runtime::analyser::party::ValuationSource;
    let l = |en: &'static str, pl: &'static str| if polish { pl } else { en };
    // Imported logs only have an advisory split. Never mix them with the live interval.
    if panel.party_import.is_some() || !panel.selected {
        return vec![];
    }
    let interval = panel.party_interval;
    let seconds = interval
        .map(|i| i.elapsed_seconds)
        .or_else(|| panel.party.iter().map(|m| m.elapsed_seconds).max());
    let source = match interval.map(|i| i.source) {
        Some(ValuationSource::Leader) => l("Leader", "Lider"),
        Some(ValuationSource::Market) => l("Market", "Rynek"),
        None => "-",
    };
    let mut loot = 0i128;
    let mut cost = 0i128;
    let mut known = !panel.party.is_empty();
    for m in &panel.party {
        known &= m.available && !m.incomplete && m.unpriced_loot == 0 && m.unpriced_supplies == 0;
        loot += i128::from(m.loot_value);
        cost += i128::from(m.supply_cost);
    }
    let gold = |amount: i128| {
        if known {
            format!("{amount} gp")
        } else {
            "-".into()
        }
    };
    vec![
        (
            l("Session", "Sesja"),
            seconds.map_or_else(
                || "-".into(),
                |s| format!("{:02}:{:02}h", s / 3600, s / 60 % 60),
            ),
        ),
        (l("Loot Type", "Wycena"), source.into()),
        (l("Loot", "Łup"), gold(loot)),
        (l("Supplies", "Koszty"), gold(cost)),
        (l("Balance", "Bilans"), gold(loot - cost)),
    ]
}

/// `HuntingAnalyser:updateWindow` colours the balance.
pub(super) fn value_colour(label: &str, value: &str) -> Color {
    if !matches!(label, "Balance" | "Bilans") || value == "-" {
        Color::srgb_u8(198, 198, 198)
    } else if value.starts_with('-') {
        Color::srgb_u8(0xf3, 0x65, 0)
    } else {
        Color::srgb_u8(0, 0xeb, 0)
    }
}

#[cfg(test)]
#[test]
fn only_a_known_balance_is_green_or_red() {
    let green = value_colour("Balance", "0 gp");
    let red = value_colour("Bilans", "-5 gp");
    let plain = value_colour("Loot", "5 gp");
    assert!(green != red && green != plain && red != plain);
    assert_eq!(value_colour("Balance", "12 gp"), green);
    assert_eq!(value_colour("Balance", "-"), plain);
}

pub(super) fn heading(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    label: &str,
    gap: f32,
) {
    let id = commands
        .spawn((
            ChildOf(parent),
            source::text(label, source::font(skins.font.clone(), false)),
            sheet::styled(
                "analyser.heading",
                Node {
                    flex_shrink: 0.,
                    margin: UiRect::top(px(gap)),
                    ..default()
                },
            ),
        ))
        .id();
    commands
        .entity(id)
        .try_insert(TextColor(Color::srgb_u8(198, 198, 198)));
}

pub(super) fn divider(commands: &mut Commands, parent: Entity, gap: f32) {
    commands.spawn((
        ChildOf(parent),
        sheet::styled(
            "analyser.divider",
            Node {
                flex_shrink: 0.,
                width: percent(100.),
                margin: UiRect::bottom(px(gap)),
                ..default()
            },
        ),
        sheet::border_color("analyser.divider"),
        sheet::background("analyser.divider"),
        crate::bevy_shell::local_art::skin::Dress::Groove,
        Pickable::IGNORE,
    ));
}

pub(super) fn row_height(tool: Tool, index: usize, count: usize) -> f32 {
    if tool == Tool::Xp && index + 1 < count {
        17.
    } else {
        19.
    }
}

#[derive(Component)]
pub struct LevelBar;

pub(super) fn level_bar(commands: &mut Commands, parent: Entity) -> Entity {
    let track = commands
        .spawn((
            ChildOf(parent),
            sheet::styled(
                "analyser.level",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            sheet::border_color("analyser.level"),
            sheet::background("analyser.level"),
            Pickable::IGNORE,
        ))
        .id();
    commands
        .spawn((
            ChildOf(track),
            LevelBar,
            sheet::styled(
                "analyser.level.bar",
                Node {
                    width: percent(0.),
                    height: percent(100.),
                    ..default()
                },
            ),
            sheet::background("analyser.level.bar"),
            crate::bevy_shell::local_art::skin::Dress::Progress,
            Pickable::IGNORE,
        ))
        .id()
}
