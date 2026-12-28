//! Channel choice and load cells of the directory.
use super::*;

pub(super) fn channel_click(
    click: On<PointerClick>,
    targets: Query<&Target, Without<InteractionDisabled>>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<PickerState>,
    settings: Option<Res<bevy::picking::PickingSettings>>,
) {
    if click.button != bevy::picking::pointer::PointerButton::Primary || !guard.allows(click.entity)
    {
        return;
    }
    let Ok(target) = targets.get(click.entity) else {
        return;
    };
    let Choice::Route(entry @ (Entry::Channel(_, _) | Entry::DefaultChannel)) = target.choice
    else {
        return;
    };
    let Some(request) = owner
        .selection
        .pending()
        .filter(|r| state.request == Some(r.id) && target.request == r.id)
    else {
        return;
    };
    if state.route.stage == Stage::Characters || !state.route.channels.contains(&entry) {
        return;
    }
    if let Entry::Channel(i, j) = entry
        && blocked(request.id, Some(&request.rows[i].channels[j].id))
    {
        return;
    }
    let now = std::time::Instant::now();
    let interval = settings.as_deref().map_or_else(
        || bevy::picking::PickingSettings::default().multi_click_interval,
        |s| s.multi_click_interval,
    );
    let double = state
        .route
        .last_click
        .is_some_and(|(previous, at)| previous == entry && now.duration_since(at) <= interval);
    state.route.last_click = Some((entry, now));
    if double || click.count >= 2 {
        state.choose(entry, &request.rows);
        state.proceed(&request.rows);
        state.route.last_click = None;
        state.revision = state.revision.wrapping_add(1);
    }
}

pub(super) fn load_cell(
    commands: &mut Commands,
    row: Entity,
    face: &Handle<Font>,
    status: Availability,
    count: Option<(u16, u16)>,
) {
    if let Some((players, limit)) = count {
        let col = child(
            commands,
            row,
            Node {
                width: percent(COLS[3]),
                flex_direction: FlexDirection::Column,
                row_gap: px(3.),
                ..default()
            },
        );
        label(
            commands,
            col,
            face,
            &format!("{players} / {limit}"),
            10.,
            Role::SelectionMuted,
        );
        let meter = child(
            commands,
            col,
            Node {
                width: percent(86.),
                max_width: px(80.),
                height: px(6.),
                border: px(1.).all(),
                ..default()
            },
        );
        commands
            .entity(meter)
            .insert((Paint(Role::RealmLoad), Surface::Inset));
        let ratio = f32::from(players) / f32::from(limit);
        let fill = child(
            commands,
            meter,
            Node {
                width: percent(100. * ratio),
                height: percent(100.),
                ..default()
            },
        );
        let load = if status == Availability::Full {
            Role::RealmLoadFull
        } else if ratio >= 0.8 {
            Role::RealmLoadHigh
        } else {
            Role::RealmLoadNormal
        };
        commands
            .entity(fill)
            .insert((Paint(load), Pickable::IGNORE));
    } else {
        matrix_cell(commands, row, face, "—", 3, 11., false);
    }
    let col = child(
        commands,
        row,
        Node {
            width: percent(COLS[4]),
            justify_content: JustifyContent::FlexEnd,
            column_gap: px(7.),
            align_items: AlignItems::Center,
            overflow: Overflow::clip(),
            ..default()
        },
    );
    let caption = match status {
        Availability::Open => "Wolny",
        Availability::Full => "Pełny",
        Availability::Offline => "Niedostępny",
    };
    label(
        commands,
        col,
        face,
        caption,
        11.,
        if status == Availability::Open {
            Role::SelectionText
        } else {
            Role::SelectionMuted
        },
    );
}
