//! The Bosstiary page: stages, filters and eight boss cards with "n / m" below them.
use super::{
    controls::{Filter, filtered, searched_bosses},
    frame::{Page, button, legend, progress, type_icon},
    model::{Card, Gallery},
    *,
};
use crate::bevy_shell::ui::sheet;

/// `StarBase` and `FilterBase`.
pub(super) fn top(commands: &mut Commands, skins: &Skins, body: Entity, view: &View) {
    let line = node(commands, body, sheet::styled("bosstiary.top", row(0.)));
    let base = framed(
        commands,
        skins,
        line,
        sheet::styled(
            "bosstiary.legend",
            Node {
                justify_content: JustifyContent::SpaceBetween,
                ..column(0.)
            },
        ),
    );
    legend(commands, skins, base);
    let base = framed(
        commands,
        skins,
        line,
        sheet::styled(
            "bosstiary.filter",
            Node {
                justify_content: JustifyContent::SpaceBetween,
                ..column(0.)
            },
        ),
    );
    commands
        .entity(base)
        .try_insert(Name::new("bosstiary.filter"));
    heading(commands, skins, base, caption("Filter", "Filtr"));
    let kinds = node(
        commands,
        base,
        sheet::styled("bosstiary.filter.types", row(0.)),
    );
    for (category, text) in [
        (1_u8, caption("Bane", "Zguba")),
        (2, caption("Archfoe", "Arcywróg")),
        (3, caption("Nemesis", "Nemezis")),
    ] {
        let index = usize::from(category) - 1;
        let place = node(
            commands,
            kinds,
            sheet::styled(
                "bosstiary.filter.type",
                Node {
                    align_items: AlignItems::Center,
                    ..row(0.)
                },
            ),
        );
        filter(
            commands,
            skins,
            place,
            text,
            Filter::Type(index),
            view.types[index],
        );
        type_icon(commands, skins, place, category);
    }
    let stages = node(
        commands,
        base,
        sheet::styled(
            "bosstiary.filter.stages",
            Node {
                width: percent(100.),
                justify_content: JustifyContent::SpaceBetween,
                ..row(0.)
            },
        ),
    );
    for (index, text) in [
        caption("No Kills", "Brak zabójstw"),
        caption("Few Kills", "Mało zabójstw"),
        caption("Prowess", "Biegłość"),
        caption("Expertise", "Ekspertyza"),
        caption("Mastery", "Mistrzostwo"),
    ]
    .into_iter()
    .enumerate()
    {
        filter(
            commands,
            skins,
            stages,
            text,
            Filter::Stage(index),
            view.stages[index],
        );
    }
}

fn filter(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    text: &str,
    filter: Filter,
    checked: bool,
) {
    let id = parts::check_box(commands, skins, parent, text, checked);
    commands.entity(id).try_insert(filter).observe(filtered);
}

pub fn search(commands: &mut Commands, skins: &Skins, parent: Entity, view: &View) {
    let field = parts::search(
        commands,
        skins,
        parent,
        SearchSpec {
            text: &view.search,
            width: px(150.),
            clear: true,
            ..default()
        },
    );
    commands
        .entity(field)
        .try_insert(controls::BossSearch)
        .observe(searched_bosses);
}

pub fn cards(
    commands: &mut Commands,
    skins: &Skins,
    page: Page,
    generation: u64,
    gallery: &Gallery,
) {
    let area = framed(
        commands,
        skins,
        page.main,
        sheet::styled(
            "bosstiary.cards",
            Node {
                width: percent(100.),
                height: px(2. * otui::BOSS_CARD_H + 5. + 10.),
                flex_wrap: FlexWrap::Wrap,
                align_content: AlignContent::Start,
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    commands
        .entity(area)
        .try_insert(Name::new("bosstiary.cards"));
    if let Some(empty) = gallery.empty {
        label(commands, skins, area, empty, GREY);
    }
    for shown in &gallery.cards {
        card(commands, skins, area, generation, shown);
    }
    let turn = |forward| Action {
        generation,
        kind: Kind::Page { forward },
    };
    let back = button(commands, skins, page.pager, ("<", 20.), turn(false));
    let place = node(
        commands,
        page.pager,
        sheet::styled(
            "bosstiary.page",
            Node {
                justify_content: JustifyContent::Center,
                ..default()
            },
        ),
    );
    let value = format!("{} / {}", gallery.page + 1, gallery.pages);
    label(commands, skins, place, value, GREY);
    let on = button(commands, skins, page.pager, (">", 20.), turn(true));
    if gallery.page == 0 {
        commands.entity(back).try_insert(InteractionDisabled);
    }
    if gallery.page + 1 >= gallery.pages {
        commands.entity(on).try_insert(InteractionDisabled);
    }
}

/// `BosstiaryItem`; an unknown boss is a black outline without a name.
fn card(commands: &mut Commands, skins: &Skins, area: Entity, generation: u64, shown: &Card) {
    let boss = &shown.boss;
    let card = framed(
        commands,
        skins,
        area,
        sheet::styled(
            "bosstiary.card",
            Node {
                width: px(otui::BOSS_CARD_W),
                height: px(otui::BOSS_CARD_H),
                ..column(0.)
            },
        ),
    );
    commands
        .entity(card)
        .try_insert(Name::new("bosstiary.card"));
    let title = if boss.known() {
        shorten(&boss.name, 19)
    } else {
        "?".into()
    };
    heading(commands, skins, card, &title);
    let line = node(
        commands,
        card,
        sheet::styled(
            "bosstiary.card.picture",
            Node {
                width: percent(100.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    parts::picture(commands, skins, line, &boss.picture(), 64.);
    let corner = node(
        commands,
        line,
        sheet::styled(
            "bosstiary.card.type",
            Node {
                position_type: PositionType::Absolute,
                ..default()
            },
        ),
    );
    type_icon(commands, skins, corner, boss.category);
    let line = node(
        commands,
        card,
        sheet::styled(
            "bosstiary.card.track",
            Node {
                width: percent(100.),
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    let kills = caption("Total Kills", "Zabójstwa");
    label(commands, skins, line, kills, GREY);
    let track = parts::check_box(
        commands,
        skins,
        line,
        caption("Track", "Śledź"),
        shown.tracked,
    );
    commands
        .entity(track)
        .try_insert(TrackToggle {
            generation,
            key: boss.key.clone(),
        })
        .observe(actions::track);
    if !shown.trackable {
        commands.entity(track).try_insert(InteractionDisabled);
    }
    progress(commands, skins, card, 47., (boss.kills, boss.goals));
}
