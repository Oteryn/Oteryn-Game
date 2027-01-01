use super::{Skins, caption};
use bevy::prelude::*;
use oteryn_client_ui::boss_encounter::{BossEncounterPanel, slot_candidates};
use oteryn_client_ui_bevy as source;
use std::fmt::Write;

pub(super) fn boss_name(panel: &BossEncounterPanel, key: &str) -> String {
    if let Some(name) = panel.boss_names.get(key).filter(|v| !v.is_empty()) {
        return name.clone();
    }
    let Some(slug) = key.strip_prefix("oteryn:creature.") else {
        return key.to_owned();
    };
    slug.split('_')
        .filter_map(|word| {
            let mut chars = word.chars();
            let initial = chars.next()?;
            Some(format!("{}{}", initial.to_uppercase(), chars.as_str()))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn line(commands: &mut Commands, parent: Entity, skins: &Skins, text: String, tone: Color) {
    commands
        .spawn((
            ChildOf(parent),
            source::text(text, source::font(skins.font.clone(), false)),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .try_insert((TextColor(tone), TextLayout::justify(Justify::Center)));
}

pub(super) fn render(
    commands: &mut Commands,
    root: Entity,
    skins: &Skins,
    panel: &BossEncounterPanel,
) -> String {
    let Some(slots) = &panel.slots else {
        return if panel.pending {
            caption("Loading boss slots…", "Wczytywanie miejsc…")
        } else {
            caption(
                "Refresh to read the available slots.",
                "Odśwież, aby sprawdzić dostępne miejsca.",
            )
        }
        .into();
    };
    let accent = Color::srgb_u8(235, 197, 124);
    let muted = Color::srgb_u8(186, 187, 190);
    let base = slots.details.as_ref().map_or(slots.bonus, |d| d.base_bonus);
    let progress = commands
        .spawn((
            ChildOf(root),
            BorderColor::all(Color::srgb_u8(36, 36, 36)),
            BackgroundColor(Color::srgba_u8(0, 0, 0, 30)),
            Node {
                width: percent(100.),
                height: px(50.),
                border: UiRect::all(px(2.)),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    line(
        commands,
        progress,
        skins,
        format!(
            "{}: {}      •      {}: {}%      •      {}: {} {}",
            caption("Boss points", "Punkty bossów"),
            slots.points,
            caption("Equipment bonus", "Premia do wyposażenia"),
            base,
            caption("Removal fee", "Koszt usunięcia"),
            slots.remove_fee,
            caption("gold", "szt. złota")
        ),
        accent,
    );
    let group = commands
        .spawn((
            ChildOf(root),
            Node {
                width: percent(100.),
                min_height: px(340.),
                flex_shrink: 0.,
                column_gap: px(1.),
                ..default()
            },
        ))
        .id();
    for index in [0usize, 2, 1] {
        let daily = index == 2;
        let active = !daily && panel.fields[1] == (index + 1).to_string();
        let key = if daily {
            slots.details.as_ref().map_or("", |d| d.boosted.as_str())
        } else {
            slots.bosses[index].as_str()
        };
        let locked = !daily && slots.unlocked & (1 << index) == 0;
        let name = if locked {
            caption("Locked", "Zablokowane").to_string()
        } else if key.is_empty() {
            caption("Empty", "Puste").to_string()
        } else {
            boss_name(panel, key)
        };
        let frame = commands
            .spawn((
                ChildOf(group),
                BorderColor {
                    top: Color::srgb_u8(116, 116, 116),
                    left: Color::srgb_u8(116, 116, 116),
                    right: Color::srgb_u8(32, 32, 32),
                    bottom: Color::srgb_u8(32, 32, 32),
                },
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    border: UiRect::all(px(if daily { 0. } else { 2. })),
                    row_gap: px(12.),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ))
            .id();
        let header = commands
            .spawn((
                ChildOf(frame),
                BackgroundColor(Color::srgba_u8(0, 0, 0, 64)),
                Node {
                    width: percent(100.),
                    min_height: px(19.),
                    align_items: AlignItems::Center,
                    ..default()
                },
            ))
            .id();
        let title = if daily {
            format!("{}: {name}", caption("Boosted boss", "Boss dnia"))
        } else {
            let mut out = format!(
                "{}{} {}: {name}",
                if active { "> " } else { "" },
                caption("Slot", "Miejsce"),
                index + 1
            );
            if let Some(details) = &slots.details
                && !locked
            {
                let _ = write!(
                    out,
                    " | +{}% {}",
                    details.bonuses[index],
                    caption("equipment loot", "do wyposażenia")
                );
            }
            out
        };
        line(
            commands,
            header,
            skins,
            title,
            if active || daily { accent } else { muted },
        );
        if locked {
            let body = commands
                .spawn((
                    ChildOf(frame),
                    Node {
                        width: percent(100.),
                        padding: UiRect::horizontal(px(20.)),
                        flex_grow: 1.,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ))
                .id();
            line(
                commands,
                body,
                skins,
                caption("This slot is locked.", "To miejsce jest zablokowane.").to_owned(),
                muted,
            );
            continue;
        }
        let portrait = commands
            .spawn((
                ChildOf(frame),
                source::frame(skins.inset.clone(), [2.; 4]),
                Node {
                    width: px(72.),
                    height: px(72.),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ))
            .id();
        let entry = panel
            .catalogue
            .as_ref()
            .and_then(|p| p.entries.iter().find(|e| e.key == key && !locked));
        if let Some(e) = entry.filter(|e| e.look != 0 && !e.object) {
            commands.spawn((
                ChildOf(portrait),
                super::super::cyclopedia::artwork::Portrait(e.look),
                Node {
                    width: px(60.),
                    height: px(60.),
                    ..default()
                },
            ));
        } else {
            let mark = if daily {
                "report-boss"
            } else {
                "widget-skills"
            };
            let badge = super::super::art::fixed(commands, &skins.font, mark, Vec2::splat(24.));
            commands.entity(portrait).add_child(badge);
        }
        if let Some(entry) = entry {
            line(
                commands,
                frame,
                skins,
                format!("{}: {}", caption("Total kills", "Zabicia"), entry.kills),
                muted,
            );
        }
        let hint = if daily {
            caption(
                "The boosted boss cannot be assigned.",
                "Bossa dnia nie można przypisać do miejsca.",
            )
        } else if key.is_empty() {
            caption("Select an eligible boss.", "Wybierz dostępnego bossa.")
        } else {
            caption("Boss assigned", "Boss przypisany")
        };
        line(commands, frame, skins, hint.to_owned(), muted);
    }
    let mut out = String::new();
    if let Some(details) = &slots.details {
        if let Some(progress) = details.progress {
            if let Some((points, bonus)) = progress.next {
                let _ = writeln!(
                    out,
                    "{}: +{bonus}% / {points} {}",
                    caption("Next bonus", "Następna premia"),
                    caption("points", "pkt")
                );
            }
            if !details.boosted.is_empty() {
                let _ = writeln!(
                    out,
                    "{}: +{}% {} / x{} {}",
                    caption("Daily boss", "Boss dnia"),
                    progress.boosted_loot,
                    caption("equipment loot", "do wyposażenia"),
                    progress.kill_multiplier,
                    caption("kill credit", "zaliczeń")
                );
            }
        }
        let remaining = slots.ready_at_ms.saturating_sub(details.now);
        if remaining > 0 {
            let _ = writeln!(
                out,
                "{}: {} s",
                caption("Cooldown", "Czas oczekiwania"),
                remaining.div_ceil(1000)
            );
        }
    }
    let status = match slots.status {
        0 => "",
        1 => caption(
            "Slot locked or boss ineligible.",
            "Miejsce zablokowane lub boss niedostępny.",
        ),
        2 => caption(
            "Slot occupied or boss already assigned.",
            "Miejsce zajęte lub boss już przypisany.",
        ),
        3 => caption(
            "Wait before changing slots.",
            "Poczekaj przed kolejną zmianą.",
        ),
        4 => caption("Not enough gold.", "Za mało złota."),
        _ => caption(
            "The change could not be applied.",
            "Nie udało się zastosować zmiany.",
        ),
    };
    if !status.is_empty() {
        let _ = writeln!(out, "{status}");
    }
    for boss in slot_candidates(panel) {
        let _ = writeln!(
            out,
            "{} {} • {} {}/3",
            if panel.fields[0] == boss.key { ">" } else { "" },
            boss.name,
            caption("stage", "etap"),
            boss.stage()
        );
    }
    out
}

#[cfg(test)]
#[test]
fn fallback_preserves_confirmed_names() {
    let mut p = BossEncounterPanel::default();
    let id = "oteryn:creature.fiona_firstdream";
    assert_eq!(boss_name(&p, id), "Fiona Firstdream");
    p.boss_names.insert(id.into(), "Fiona I".into());
    assert_eq!(boss_name(&p, id), "Fiona I");
}
