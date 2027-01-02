//! Channel choice and load cells of the directory.
use super::*;
use crate::bevy_shell::ui::sheet;

pub(super) fn channel_click(
    click: On<PointerClick>,
    targets: Query<&Target, Without<InteractionDisabled>>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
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
    if state.request != Some(target.request) {
        return;
    }
    if state.route.stage == Stage::Characters || !state.route.channels.contains(&entry) {
        return;
    }
    // The worlds and channels of the server, chosen before the characters are known.
    let topology = owner
        .selection
        .topology_pending()
        .is_some_and(|request| request.id == target.request);
    if topology {
        if let Entry::Channel(world, channel) = entry
            && double_click(&click, entry, &mut state, settings.as_deref())
        {
            owner
                .selection
                .respond_topology(target.request, world, channel);
        }
        return;
    }
    let Some(request) = owner
        .selection
        .pending()
        .filter(|request| request.id == target.request)
    else {
        return;
    };
    if let Entry::Channel(i, j) = entry
        && blocked(request.id, Some(&request.rows[i].channels[j].id))
    {
        return;
    }
    if double_click(&click, entry, &mut state, settings.as_deref()) {
        state.choose(entry, &request.rows);
        state.proceed(&request.rows);
        state.revision = state.revision.wrapping_add(1);
    }
}

fn double_click(
    click: &PointerClick,
    entry: Entry,
    state: &mut PickerState,
    settings: Option<&bevy::picking::PickingSettings>,
) -> bool {
    let now = std::time::Instant::now();
    let interval = settings.map_or_else(
        || bevy::picking::PickingSettings::default().multi_click_interval,
        |s| s.multi_click_interval,
    );
    let double = state
        .route
        .last_click
        .is_some_and(|(previous, at)| previous == entry && now.duration_since(at) <= interval);
    let double = double || click.count >= 2;
    state.route.last_click = (!double).then_some((entry, now));
    double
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
            sheet::styled(
                "selection.channel.load",
                Node {
                    width: percent(COLS[3]),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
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
            sheet::styled(
                "selection.channel.meter",
                Node {
                    width: percent(86.),
                    ..default()
                },
            ),
        );
        commands
            .entity(meter)
            .insert((Paint(Role::RealmLoad), Surface::Inset));
        let ratio = f32::from(players) / f32::from(limit);
        let fill = child(
            commands,
            meter,
            sheet::styled(
                "selection.channel.meter.fill",
                Node {
                    width: percent(100. * ratio),
                    height: percent(100.),
                    ..default()
                },
            ),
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
        sheet::styled(
            "selection.channel.state",
            Node {
                width: percent(COLS[4]),
                justify_content: JustifyContent::FlexEnd,
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                ..default()
            },
        ),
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
