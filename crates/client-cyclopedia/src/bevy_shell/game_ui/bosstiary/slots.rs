//! The Boss Slots page: the bonus, the boosted boss and the two slots.
use super::{
    super::bestiary::bars::RUNNING,
    controls::{found_bosses, picked_boss},
    frame::{button, progress, type_icon},
    model::{Slot, Slots},
    *,
};
use crate::bevy_shell::ui::sheet;

/// `SlotBossSlots`.
const SLOT: Vec2 = Vec2::new(223., 360.);

/// The rows of the three boss lists and the picked row of each.
pub type Lists = [(Vec<Row>, Option<usize>); 3];

/// Draws the page and returns the search fields of the two slots.
pub fn page(
    commands: &mut Commands,
    skins: &Skins,
    main: Entity,
    generation: u64,
    slots: Option<&Slots>,
    (view, rows): (&View, &Lists),
) -> [Option<Entity>; SLOT_LISTS] {
    let mut fields = [None; SLOT_LISTS];
    let Some(slots) = slots else {
        let text = caption("Loading boss slots…", "Wczytywanie miejsc…");
        label(commands, skins, main, text, GREY);
        return fields;
    };
    top(commands, skins, main, slots);
    let line = node(
        commands,
        main,
        sheet::styled(
            "bosstiary.slots.line",
            Node {
                width: percent(100.),
                justify_content: JustifyContent::SpaceBetween,
                ..row(0.)
            },
        ),
    );
    for (index, field) in fields.iter_mut().enumerate() {
        if index == 1 {
            boosted(commands, skins, line, slots.boosted.as_ref());
        }
        *field = slot(
            commands,
            skins,
            line,
            (generation, index),
            &slots.slots[index],
            (&view.finds[index], &rows[index]),
        );
    }
    fields
}

/// A refused read is repeated only by the player.
pub fn refused(commands: &mut Commands, skins: &Skins, main: Entity, generation: u64) {
    let text = caption(
        "The boss slots could not be read.",
        "Nie udało się odczytać miejsc.",
    );
    label(commands, skins, main, text, GREY);
    let action = Action {
        generation,
        kind: Kind::Request(Intent::SlotsDetailed),
    };
    button(
        commands,
        skins,
        main,
        (caption("Refresh", "Odśwież"), 84.),
        action,
    );
}

fn top(commands: &mut Commands, skins: &Skins, main: Entity, slots: &Slots) {
    let base = framed(
        commands,
        skins,
        main,
        sheet::styled(
            "bosstiary.progress",
            Node {
                width: percent(100.),
                justify_content: JustifyContent::SpaceBetween,
                ..column(0.)
            },
        ),
    );
    commands
        .entity(base)
        .try_insert(Name::new("bosstiary.progress"));
    heading(commands, skins, base, caption("Progress", "Postęp"));
    let line = node(
        commands,
        base,
        sheet::styled(
            "bosstiary.progress.line",
            Node {
                width: percent(100.),
                align_items: AlignItems::Center,
                ..row(0.)
            },
        ),
    );
    let text = caption("Boss Points", "Punkty bossów");
    label(commands, skins, line, text, GREY);
    let place = node(
        commands,
        line,
        sheet::styled(
            "bosstiary.progress.bar",
            Node {
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    let points = format!("{}/{}", slots.points, slots.target);
    let part = (slots.points.into(), slots.target.into());
    parts::progress(commands, skins, place, part, &points, RUNNING);
    node(
        commands,
        line,
        sheet::styled(
            "bosstiary.progress.space",
            Node {
                flex_grow: 1.,
                ..default()
            },
        ),
    );
    let bonus = label(
        commands,
        skins,
        line,
        format!(
            "{}: {}% {}: {}%",
            caption("Equipment Loot Bonus", "Premia łupu"),
            slots.bonus,
            caption("Next", "Następna"),
            slots.bonus.saturating_add(1)
        ),
        GREY,
    );
    commands.entity(bonus).try_insert((
        Pickable::default(),
        HoverText(
            caption(
                "Whenever you defeat a creature, it drops a set of loot with a\n\
                 certain chance. The equipment loot bonus shows your chance to\n\
                 get a second set of loot, but limited to equipment.",
                "Pokonane stworzenie z pewną szansą zostawia łup. Premia\n\
                 do wyposażenia to szansa na drugi łup, ale tylko\n\
                 z wyposażeniem.",
            )
            .into(),
        ),
    ));
}

/// The portrait with the type icon at its left, and the kills below it.
fn body(commands: &mut Commands, skins: &Skins, parent: Entity, boss: Option<&Boss>) {
    let place = node(
        commands,
        parent,
        sheet::styled(
            "bosstiary.boss",
            Node {
                align_items: AlignItems::Start,
                ..row(0.)
            },
        ),
    );
    // The boost and the slot name the boss, so its picture is never the outline.
    let picture = boss.map_or(Picture::Unknown, |boss| {
        Boss {
            kills: boss.kills.max(1),
            ..boss.clone()
        }
        .picture()
    });
    if let Some(boss) = boss {
        type_icon(commands, skins, place, boss.category);
    }
    parts::picture(commands, skins, place, &picture, 64.);
    let Some(boss) = boss else {
        return;
    };
    node(
        commands,
        parent,
        sheet::styled(
            "bosstiary.boss.gap",
            Node {
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    let text = caption("Total Kills", "Zabójstwa");
    label(commands, skins, parent, text, GREY);
    progress(commands, skins, parent, 42., (boss.kills, boss.goals));
}

fn boosted(
    commands: &mut Commands,
    skins: &Skins,
    line: Entity,
    boosted: Option<&(String, Option<Boss>)>,
) {
    let place = node(
        commands,
        line,
        sheet::styled(
            "bosstiary.boosted",
            Node {
                align_items: AlignItems::Center,
                ..column(0.)
            },
        ),
    );
    let Some((name, boss)) = boosted else {
        return;
    };
    let title = format!(
        "{}: {}",
        caption("Boosted Boss", "Boss dnia"),
        shorten(name, 18)
    );
    heading(commands, skins, place, &title);
    node(
        commands,
        place,
        sheet::styled(
            "bosstiary.boosted.gap",
            Node {
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    body(commands, skins, place, boss.as_ref());
    // The server counts a kill of the boosted boss three times (`kill_credit`).
    let text = caption("Kill bonus: 3x", "Premia do zabójstw: 3x");
    label(commands, skins, place, text, GREY);
}

/// Draws one slot and returns its search field, if it is free.
fn slot(
    commands: &mut Commands,
    skins: &Skins,
    line: Entity,
    (generation, index): (u64, usize),
    slot: &Slot,
    (find, (rows, picked)): (&str, &(Vec<Row>, Option<usize>)),
) -> Option<Entity> {
    let base = framed(
        commands,
        skins,
        line,
        sheet::styled(
            format!("bosstiary.slot.{index}"),
            Node {
                width: px(SLOT.x),
                height: px(SLOT.y),
                align_items: AlignItems::Center,
                ..column(3.)
            },
        ),
    );
    let state = match slot {
        Slot::Locked => caption("Locked", "Zablokowane"),
        Slot::Choose => caption("Select Boss", "Wybierz bossa"),
        Slot::Filled { name, .. } => name.as_str(),
    };
    let title = format!("{} {}: {state}", caption("Slot", "Miejsce"), index + 1);
    heading(commands, skins, base, &title);
    match slot {
        Slot::Locked => {
            let place = node(
                commands,
                base,
                sheet::styled(
                    "bosstiary.slot.locked",
                    Node {
                        flex_grow: 1.,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ),
            );
            let text = if index == 0 {
                caption(
                    "Unlocks if you reach the\nProwess level for any boss",
                    "Odblokujesz je, gdy osiągniesz\nbiegłość u dowolnego bossa",
                )
            } else {
                caption(
                    "Unlocks at\n1500 Boss Points",
                    "Odblokujesz je za\n1500 punktów bossów",
                )
            };
            let text = paragraph(commands, skins, place, text);
            commands
                .entity(text)
                .try_insert(TextLayout::justify(Justify::Center));
            None
        }
        Slot::Choose => {
            let place = node(
                commands,
                base,
                sheet::styled(
                    "bosstiary.slot.list",
                    Node {
                        flex_shrink: 0.,
                        ..column(0.)
                    },
                ),
            );
            let list = parts::list(
                commands,
                place,
                ListSpec {
                    cells: Cells::Tiles(Vec2::new(92., 107.)),
                    count: rows.len(),
                    selected: *picked,
                    remember: None,
                },
            );
            commands
                .entity(list)
                .try_insert(BossList(index))
                .observe(fill)
                .observe(picked_boss);
            let field = parts::search(
                commands,
                skins,
                base,
                SearchSpec {
                    text: find,
                    width: px(212.),
                    clear: true,
                    ..default()
                },
            );
            commands
                .entity(field)
                .try_insert(BossFind(index))
                .observe(found_bosses);
            let line = node(
                commands,
                base,
                sheet::styled(
                    "bosstiary.slot.select",
                    Node {
                        width: percent(100.),
                        justify_content: JustifyContent::End,
                        ..row(0.)
                    },
                ),
            );
            let select = button(
                commands,
                skins,
                line,
                (caption("Select", "Wybierz"), 48.),
                Action {
                    generation,
                    kind: Kind::Select(index),
                },
            );
            if picked.is_none() {
                commands.entity(select).try_insert(InteractionDisabled);
            }
            Some(field)
        }
        Slot::Filled {
            boss,
            bonus,
            fee,
            affordable,
            ..
        } => {
            node(
                commands,
                base,
                sheet::styled(
                    "bosstiary.slot.gap",
                    Node {
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
            );
            body(commands, skins, base, boss.as_ref());
            let text = format!(
                "{}: {bonus}%",
                caption("Equipment loot bonus", "Premia łupu")
            );
            label(commands, skins, base, text, GREY);
            node(
                commands,
                base,
                sheet::styled(
                    "bosstiary.slot.space",
                    Node {
                        flex_grow: 1.,
                        ..default()
                    },
                ),
            );
            let price = thousands(*fee);
            let remove = button(
                commands,
                skins,
                base,
                (caption("Remove", "Usuń"), 128.),
                Action {
                    generation,
                    kind: Kind::Remove(index),
                },
            );
            commands
                .entity(remove)
                .try_insert(HoverText(if model::pl() {
                    format!("Usunięcie wybranego bossa z tego miejsca kosztuje {price} złota.")
                } else {
                    format!(
                        "It will cost you {price} gold to remove the currently selected boss \
                         from this slot."
                    )
                }));
            if !affordable {
                commands.entity(remove).try_insert(InteractionDisabled);
            }
            let value = framed(
                commands,
                skins,
                base,
                sheet::styled(
                    "bosstiary.slot.price",
                    Node {
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
            );
            let text = format!("{price} {}", caption("gold", "złota"));
            let ink = if *affordable { GREY } else { RED };
            label(commands, skins, value, text, ink);
            None
        }
    }
}

/// `SelectBossBossSlots`.
fn fill(
    event: On<FillCell>,
    lists: Query<&BossList>,
    state: Res<State>,
    skins: Res<Skins>,
    mut commands: Commands,
) {
    let Some(row) = lists
        .get(event.list)
        .ok()
        .and_then(|list| state.rows[list.0].0.get(event.index))
    else {
        return;
    };
    let commands = &mut commands;
    let cell = framed(
        commands,
        &skins,
        event.cell,
        sheet::styled(
            "bosstiary.choice",
            Node {
                align_items: AlignItems::Center,
                ..column(0.)
            },
        ),
    );
    heading(commands, &skins, cell, &shorten(&row.name, 12));
    parts::picture(commands, &skins, cell, &row.picture, 64.);
    let corner = node(
        commands,
        cell,
        sheet::styled(
            "bosstiary.choice.type",
            Node {
                position_type: PositionType::Absolute,
                ..default()
            },
        ),
    );
    type_icon(commands, &skins, corner, row.category);
}
