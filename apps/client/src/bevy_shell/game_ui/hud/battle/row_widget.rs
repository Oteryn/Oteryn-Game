use super::*;

// The retained row is composed under the current battle region and admitted generation.
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn(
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
            HudAction {
                generation,
                command: Command::Attack(row.entity),
            },
            Node {
                width: percent(100.),
                height: px(22.),
                flex_shrink: 0.,
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .observe(click)
        .observe(press)
        .observe(keyboard)
        .observe(release)
        .observe(drag_end)
        .id();
    if disabled {
        commands.entity(entry).try_insert(InteractionDisabled);
    }
    let target = panel
        .combat
        .is_some_and(|combat| combat.target == Some(row.entity));
    let icon = commands
        .spawn((
            TargetFrame(row.entity),
            portrait::Shown::default(),
            Node {
                width: px(CREATURE_ICON),
                height: px(CREATURE_ICON),
                margin: UiRect::all(px(1.)),
                border: UiRect::all(px(1.)),
                ..default()
            },
            BorderColor::all(if target {
                Color::srgb_u8(220, 40, 40)
            } else {
                Color::NONE
            }),
            Pickable::IGNORE,
        ))
        .id();
    let player_status = live_status.0 && row.kind == oteryn_session::EntityKind::Player;
    let caption_row = commands
        .spawn((
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                left: px(22.),
                right: px(if player_status { 39. } else { 0. }),
                top: px(0.),
                height: px(15.),
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .id();
    let shield = glyphs::spawn(commands, row.entity, glyphs::Kind::Shield);
    let skull = glyphs::spawn(commands, row.entity, glyphs::Kind::Skull);
    let caption = commands
        .spawn((
            RowCaption(row.entity),
            source::text(name(row), source::font(skins.font.clone(), false)),
        ))
        .id();
    commands
        .entity(caption_row)
        .add_children(&[shield, skull, caption]);
    let track = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(22.),
                right: px(0.),
                height: px(5.),
                top: px(15.),
                border: UiRect::all(px(1.)),
                ..default()
            },
            BorderColor::all(Color::BLACK),
            Pickable::IGNORE,
        ))
        .id();
    let health = crate::play::battle_row_health(row);
    let fill = commands
        .spawn((
            HealthFill(row.entity),
            Node {
                width: percent(f32::from(health.min(100))),
                height: percent(100.),
                ..default()
            },
            BackgroundColor(crate::bevy_shell::health_circle::health_colour(
                u32::from(health),
                100,
            )),
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(track).add_child(fill);
    commands
        .entity(entry)
        .add_children(&[icon, caption_row, track]);
    if player_status || live_status.1 {
        super::live_status::spawn(commands, skins, entry, generation, row, player_status);
    }
    commands.entity(parent).add_child(entry);
    entry
}
