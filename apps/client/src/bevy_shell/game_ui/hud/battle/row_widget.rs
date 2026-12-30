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
            crate::bevy_shell::primary_button::KeyActivated,
            HudAction {
                generation,
                command: Command::Attack(row.entity),
            },
            Node {
                width: percent(100.),
                height: px(ROW_HEIGHT),
                margin: UiRect::bottom(px(5.)),
                flex_shrink: 0.,
                overflow: Overflow::clip(),
                ..default()
            },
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
            Node {
                // The 1 px target outline surrounds the full 18 px outfit.
                width: px(CREATURE_ICON + 2.),
                height: px(CREATURE_ICON + 2.),
                flex_shrink: 0.,
                border: UiRect::all(px(1.)),
                ..default()
            },
            BorderColor::all(frame),
            Pickable::IGNORE,
        ))
        .id();
    let player_status = live_status.0 && row.kind == oteryn_session::EntityKind::Player;
    let caption_row = commands
        .spawn((
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                left: px(BAR_LEFT),
                right: px(if player_status { 44. } else { 1. }),
                top: px(0.),
                height: px(15.),
                overflow: Overflow::clip(),
                ..default()
            },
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
            Node {
                // Let party marks consume their own space, then measure the remaining width.
                min_width: px(0.),
                flex_grow: 1.,
                flex_basis: px(0.),
                ..default()
            },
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
            Node {
                position_type: PositionType::Absolute,
                left: px(BAR_LEFT),
                right: px(5.),
                height: px(5.),
                top: px(15.),
                border: UiRect::all(px(1.)),
                ..default()
            },
            BorderColor::all(Color::BLACK),
            BackgroundColor(Color::srgb_u8(43, 43, 43)),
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
    track
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creature_row_follows_otui_portrait_bar_and_gutter() -> live_state_tests::TestResult {
        let (mut app, _commands, _outbox) = super::super::super::tests::app()?;
        let mut frames = app
            .world_mut()
            .query_filtered::<(&Node, &ChildOf), With<TargetFrame>>();
        let mut fills = app
            .world_mut()
            .query_filtered::<&ChildOf, With<HealthFill>>();
        let world = app.world();
        let (portrait, parent) = frames.iter(world).next().ok_or("portrait")?;
        assert_eq!((portrait.width, portrait.height), (px(20.), px(20.)));
        let row = world.get::<Node>(parent.parent()).ok_or("battle row")?;
        assert_eq!((row.height, row.margin.bottom), (px(20.), px(5.)));
        let bar = fills.iter(world).next().ok_or("health fill")?.parent();
        let track = world.get::<Node>(bar).ok_or("health track")?;
        assert_eq!((track.left, track.right), (px(25.), px(5.)));
        assert_eq!((track.top, track.height), (px(15.), px(5.)));
        Ok(())
    }

    #[test]
    fn hidden_category_uses_the_same_inset_as_a_pressed_filter() {
        let idle = filter_edge(false, false, false);
        let checked = filter_edge(true, false, false);
        assert_ne!(idle, filter_edge(false, true, false));
        assert_ne!(checked, idle);
        assert_eq!(checked, filter_edge(false, false, true));
        assert_eq!(checked.top, idle.bottom);
        assert_ne!(checked, filter_edge(true, true, false));
    }
}
