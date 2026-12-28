//! Tracker toggles on the boss cards.
use super::*;

/// Tibia's "Track kills" checkbox on each boss entry; the server takes a Bosstiary tracker
/// change only after the boss's first credited kill.
pub(super) fn track_toggles(
    commands: &mut Commands,
    skins: &Skins,
    root: Entity,
    generation: u64,
    panel: &oteryn_client_ui::boss_encounter::BossEncounterPanel,
    tracking: &Tracking,
    at: usize,
) {
    if let Some(feedback) = tracking.feedback {
        let line = commands
            .spawn((
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
                Text::new(feedback),
                TextFont {
                    font: skins.font.clone().into(),
                    font_size: 11.0.into(),
                    ..default()
                },
            ))
            .id();
        commands.entity(root).add_child(line);
    }
    for entry in catalogue_cards(panel)
        .into_iter()
        .skip(at * CARDS_PER_VIEW)
        .take(CARDS_PER_VIEW)
    {
        let tracked = tracking.keys.contains(&entry.key);
        let row = commands
            .spawn(Node {
                row_gap: px(2.),
                align_items: AlignItems::Center,
                padding: UiRect::all(px(4.)),
                width: px(super::super::otui::BOSS_CARD_W),
                min_height: px(super::super::otui::BOSS_CARD_H),
                max_width: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                border: UiRect::all(px(1.)),
                ..default()
            })
            .id();
        let selected = panel.fields[0] == entry.key;
        let tier = match entry.category {
            1 => Color::srgb_u8(109, 172, 156),
            2 => Color::srgb_u8(134, 165, 203),
            _ => Color::srgb_u8(199, 139, 92),
        };
        let category = match entry.category {
            1 => caption("Bane", "Zguba"),
            2 => caption("Archfoe", "Arcywróg"),
            3 => caption("Nemesis", "Nemezis"),
            _ => entry.category_name(),
        };

        commands.spawn((
            ChildOf(row),
            Node {
                width: percent(100.),
                justify_content: JustifyContent::Center,
                padding: UiRect::vertical(px(2.)),
                ..default()
            },
            Text::new(format!(
                "{category}   /   {}: {}",
                caption("Kills", "Zabicia"),
                entry.kills
            )),
            TextFont {
                font: skins.font.clone().into(),
                font_size: 9.0.into(),
                ..default()
            },
            TextColor(tier),
            BackgroundColor(Color::srgb_u8(43, 43, 43)),
        ));
        let portrait = commands
            .spawn((
                ChildOf(row),
                bevy::ui_widgets::Button,
                bevy::input_focus::tab_navigation::TabIndex(0),
                SelectCard {
                    generation,
                    key: entry.key.clone(),
                },
                BackgroundColor(Color::srgb_u8(36, 36, 36)),
                Node {
                    width: px(40.),
                    height: px(40.),
                    align_self: AlignSelf::Center,
                    overflow: Overflow::clip(),
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .observe(select_card)
            .id();
        if entry.look != 0 && !entry.object {
            commands
                .entity(portrait)
                .try_insert(super::super::cyclopedia::artwork::Portrait(entry.look));
        } else if entry.object
            && let Ok(id) = u16::try_from(entry.look)
            && id != 0
        {
            commands.entity(portrait).try_insert((
                super::super::projection::ItemArtwork {
                    key: (id, 1, 0),
                    show_count: false,
                },
                ImageNode {
                    color: Color::NONE,
                    ..default()
                },
            ));
        } else {
            commands.spawn((
                ChildOf(portrait),
                oteryn_client_ui_bevy::text(
                    entry.name.chars().next().unwrap_or('?').to_string(),
                    oteryn_client_ui_bevy::font(skins.font.clone(), false),
                ),
            ));
        }
        let mut card = entry.name.clone();
        for (i, stage) in [
            caption("Prowess", "Biegłość"),
            caption("Expertise", "Ekspertyza"),
            caption("Mastery", "Mistrzostwo"),
        ]
        .iter()
        .enumerate()
        {
            card.push_str(&format!(
                "\n{stage}: {}/{} +{}",
                entry.kills.min(entry.thresholds[i]),
                entry.thresholds[i],
                entry.points[i]
            ));
        }
        let edge = if selected {
            Color::srgb_u8(207, 172, 99)
        } else {
            Color::srgb_u8(36, 36, 36)
        };
        commands.entity(row).try_insert((
            BorderColor::all(edge),
            BackgroundColor(if selected {
                Color::srgb_u8(70, 65, 57)
            } else {
                Color::srgb_u8(72, 72, 72)
            }),
        ));
        let meter = commands
            .spawn((
                ChildOf(row),
                BackgroundColor(Color::srgb_u8(32, 32, 32)),
                Node {
                    width: percent(100.),
                    height: px(4.),
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .id();
        // Each segment represents one tier, even when the thresholds differ sharply.
        let mut previous = 0;
        for threshold in entry.thresholds {
            let segment = commands
                .spawn((
                    ChildOf(meter),
                    Node {
                        height: percent(100.),
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        margin: UiRect::horizontal(px(1.)),
                        ..default()
                    },
                    BackgroundColor(Color::srgb_u8(19, 19, 19)),
                ))
                .id();
            let span = threshold.saturating_sub(previous).max(1);
            let progress = entry.kills.saturating_sub(previous).min(span);
            commands.spawn((
                ChildOf(segment),
                BackgroundColor(tier),
                Node {
                    height: percent(100.),
                    width: percent(100. * progress as f32 / span as f32),
                    ..default()
                },
            ));
            previous = threshold;
        }
        let name = commands
            .spawn((
                Node {
                    min_width: px(0.),
                    width: percent(100.),
                    flex_grow: 1.,
                    ..default()
                },
                Text::new(card),
                TextColor(if selected {
                    Color::srgb_u8(255, 230, 174)
                } else {
                    Color::srgb_u8(224, 225, 228)
                }),
                TextFont {
                    font: skins.font.clone().into(),
                    font_size: 9.0.into(),
                    ..default()
                },
            ))
            .id();
        let button = commands
            .spawn((
                oteryn_client_ui_bevy::button(skins.buttons.clone(), 126.),
                TrackToggle {
                    generation,
                    key: entry.key.clone(),
                    track: !tracked,
                },
            ))
            .observe(track)
            .id();
        if !tracking.ready || entry.kills == 0 {
            commands
                .entity(button)
                .try_insert(bevy::ui::InteractionDisabled);
        }
        let caption = commands
            .spawn((
                Text::new(if tracked {
                    caption("Stop tracking kills", "Zakończ śledzenie")
                } else {
                    caption("Track kills", "Śledź zabójstwa")
                }),
                TextFont {
                    font: skins.font.clone().into(),
                    font_size: 9.0.into(),
                    ..default()
                },
            ))
            .id();
        commands.entity(button).add_child(caption);
        commands
            .entity(name)
            .try_insert((
                Pickable::default(),
                bevy::ui_widgets::Button,
                SelectCard {
                    generation,
                    key: entry.key.clone(),
                },
            ))
            .observe(select_card);
        commands.entity(row).add_children(&[name, button]);
        commands.entity(root).add_child(row);
    }
}
