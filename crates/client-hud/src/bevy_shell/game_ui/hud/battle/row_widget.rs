use super::*;
use crate::bevy_shell::ui::sheet;

// The retained row is composed under the current battle region and admitted generation.
#[allow(clippy::too_many_arguments)]
pub fn spawn(
    commands: &mut Commands,
    skins: &Skins,
    generation: u64,
    row: &WorldSpatialEntity,
    disabled: bool,
    panel: &oteryn_client_ui::battle::BattlePanel,
    live_status: (bool, bool),
    parent: Entity,
) -> Entity {
    let entry = commands
        .spawn((
            Pickable::default(),
            bevy::picking::hover::Hovered::default(),
            Chord::default(),
            bevy::input_focus::tab_navigation::TabIndex(0),
            crate::bevy_shell::primary_button::KeyActivated,
            HudAction {
                generation,
                command: Command::Attack(row.entity),
            },
            sheet::styled(
                "battle.row",
                Node {
                    width: percent(100.),
                    height: px(ROW_HEIGHT),
                    flex_shrink: 0.,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
        ))
        .observe(click)
        .observe(press)
        .observe(release)
        .observe(drag_end)
        .id();
    if disabled {
        commands.entity(entry).try_insert(InteractionDisabled);
    }
    let target = panel.combat.and_then(|combat| combat.target);
    let (_, frame) = marks::row_colors(row.entity, target, None, false);
    let icon = commands
        .spawn((
            TargetFrame(row.entity),
            portrait::Shown::default(),
            sheet::styled(
                "battle.row.frame",
                Node {
                    // The 1 px target outline surrounds the full 18 px outfit.
                    width: px(CREATURE_ICON + 2.),
                    height: px(CREATURE_ICON + 2.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            BorderColor::all(frame),
            Pickable::IGNORE,
        ))
        .id();
    let player_status = live_status.0 && row.kind == oteryn_session::EntityKind::Player;
    let caption_row = commands
        .spawn((
            Pickable::IGNORE,
            sheet::styled(
                "battle.row.head",
                Node {
                    position_type: PositionType::Absolute,
                    left: px(BAR_LEFT),
                    right: px(if player_status { 44. } else { 1. }),
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
        ))
        .id();
    let shield = glyphs::spawn(commands, row.entity, glyphs::Kind::Shield);
    let skull = glyphs::spawn(commands, row.entity, glyphs::Kind::Skull);
    let mut font = source::font(skins.font.clone(), false);
    font.font_size = bevy::text::FontSize::Px(11.);
    font.font_smoothing = bevy::text::FontSmoothing::AntiAliased;
    let caption = commands
        .spawn((RowCaption(row.entity), source::text(name(row), font)))
        .try_insert((
            // Let party marks consume their own space, then measure the remaining width.
            sheet::styled(
                "battle.row.caption",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    ..default()
                },
            ),
            TextLayout::linebreak(bevy::text::LineBreak::NoWrap),
            TextColor(marks::row_colors(row.entity, target, None, false).0),
        ))
        .id();
    commands
        .entity(caption_row)
        .add_children(&[shield, skull, caption]);
    commands.entity(entry).add_children(&[icon, caption_row]);
    if row.kind == oteryn_session::EntityKind::Creature {
        for slot in 0..glyphs::ICON_SLOTS {
            let icon = glyphs::icon_slot(commands, row.entity, slot);
            commands.entity(entry).add_child(icon);
        }
    }
    if !oteryn_client_ui::creature_health_hidden::hidden(row) {
        let track = health_track(commands, row);
        commands.entity(entry).add_child(track);
    }
    if player_status || live_status.1 {
        super::live_status::spawn(commands, skins, entry, generation, row, player_status);
    }
    commands.entity(parent).add_child(entry);
    entry
}

fn health_track(commands: &mut Commands, row: &WorldSpatialEntity) -> Entity {
    let track = commands
        .spawn((
            sheet::styled(
                "battle.row.health",
                Node {
                    position_type: PositionType::Absolute,
                    left: px(BAR_LEFT),
                    ..default()
                },
            ),
            sheet::border_color("battle.row.health"),
            sheet::background("battle.row.health"),
            Pickable::IGNORE,
        ))
        .id();
    let health = crate::play::battle_row_health(row);
    let fill = commands
        .spawn((
            HealthFill(row.entity),
            sheet::styled(
                "battle.row.health.fill",
                Node {
                    width: percent(f32::from(health.min(100))),
                    height: percent(100.),
                    ..default()
                },
            ),
            BackgroundColor(crate::bevy_shell::health_circle::health_colour(
                u32::from(health),
                100,
            )),
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(track).add_child(fill);
    track
}
