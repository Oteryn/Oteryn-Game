//! Character picker input: button activation, Escape and row clicks.
use super::*;

pub(super) fn activate(
    event: On<Activate>,
    choices: Query<(&Target, Has<InteractionDisabled>)>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<PickerState>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok((target, disabled)) = choices.get(event.entity) else {
        return;
    };
    if disabled || state.request != Some(target.request) {
        return;
    }
    match target.choice {
        Choice::Topology(world, channel) => {
            owner
                .selection
                .respond_topology(target.request, world, channel);
            return;
        }
        Choice::TopologyCancel => {
            if owner
                .selection
                .topology_pending()
                .is_some_and(|r| r.id == target.request)
            {
                owner.cancel_login();
            }
            return;
        }
        _ => {}
    }
    let Some(request) = owner
        .selection
        .pending()
        .filter(|request| request.id == target.request)
    else {
        return;
    };
    let action = match target.choice {
        Choice::Row(index) => {
            if request.rows.get(index).is_some_and(|row| row.available) {
                if state.selected != Some(index) {
                    state.channel = None;
                }
                state.selected = Some(index);
            }
            None
        }
        Choice::Channel => {
            if let Some(row) = state.selected.and_then(|index| request.rows.get(index)) {
                state.channel = match state.channel {
                    None if !row.channels.is_empty() => Some(0),
                    Some(index) if index + 1 < row.channels.len() => Some(index + 1),
                    _ => None,
                };
            }
            None
        }
        Choice::Play | Choice::Train => state
            .selected
            .and_then(|index| request.rows.get(index))
            .filter(|row| row.available)
            .map(|row| {
                let character_id = row.character.character_id.clone();
                let channel_id = state
                    .channel
                    .and_then(|index| row.channels.get(index))
                    .map(|channel| channel.id.clone());
                if matches!(target.choice, Choice::Train) {
                    return SelectionAction::Train {
                        character_id,
                        channel_id,
                    };
                }
                SelectionAction::Play {
                    character_id,
                    channel_id,
                }
            }),
        Choice::Mark => {
            training::toggle(&mut state, &request.rows);
            None
        }
        Choice::TrainMarked => training::batch(&state, &request.rows),
        Choice::Account => Some(SelectionAction::AccountServices),
        Choice::Create => Some(SelectionAction::Create),
        Choice::Refresh => Some(SelectionAction::Refresh),
        Choice::Cancel => Some(SelectionAction::Cancel),
        Choice::Topology(..) | Choice::TopologyCancel => None,
    };
    if let Some(action) = action {
        if matches!(action, SelectionAction::Cancel) {
            owner.cancel_picker(target.request);
        } else {
            #[cfg(feature = "e2e-automation")]
            let play = matches!(action, SelectionAction::Play { .. });
            let _accepted = owner.selection.respond(target.request, action);
            #[cfg(feature = "e2e-automation")]
            if play && _accepted {
                owner.automation_mark(crate::automation::trace::Milestone::CharacterSelected);
            }
        }
    }
    state.revision = state.revision.wrapping_add(1);
}

/// Escape replies through the same request identity as the Cancel button.
pub(in crate::bevy_shell) fn keyboard(
    mut keys: MessageReader<bevy::input::keyboard::KeyboardInput>,
    roots: Query<Entity, With<Picker>>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<PickerState>,
) {
    if !roots.iter().any(|entity| guard.allows(entity)) {
        keys.clear();
        return;
    }
    for key in keys
        .read()
        .filter(|key| key.state == bevy::input::ButtonState::Pressed && !key.repeat)
    {
        if owner
            .selection
            .topology_pending()
            .is_some_and(|r| state.request == Some(r.id))
        {
            if key.key_code == KeyCode::Escape {
                owner.cancel_login();
            }
            continue;
        }
        let Some(request) = owner
            .selection
            .pending()
            .filter(|request| state.request == Some(request.id))
        else {
            continue;
        };
        if key.key_code == KeyCode::Escape {
            let id = request.id;
            owner.cancel_picker(id);
            continue;
        }
        let forward = match key.key_code {
            KeyCode::ArrowDown => true,
            KeyCode::ArrowUp => false,
            _ => continue,
        };
        let position = state
            .selected
            .and_then(|current| state.order.iter().position(|&row| row == current));
        let next = if forward {
            state
                .order
                .iter()
                .skip(position.map_or(0, |i| i + 1))
                .copied()
                .find(|&i| request.rows[i].available)
        } else {
            state
                .order
                .iter()
                .take(position.unwrap_or(state.order.len()))
                .rev()
                .copied()
                .find(|&i| request.rows[i].available)
        };
        if let Some(next) = next {
            state.selected = Some(next);
            state.reveal_selection = true;
            state.channel = None;
            state.last_click = None;
            state.revision = state.revision.wrapping_add(1);
        }
    }
}

pub(super) fn row_click(
    event: On<PointerClick>,
    targets: Query<(&Target, Has<InteractionDisabled>)>,
    guard: ModalGuard,
    settings: Option<Res<bevy::picking::PickingSettings>>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<PickerState>,
) {
    if event.button != bevy::picking::pointer::PointerButton::Primary || !guard.allows(event.entity)
    {
        return;
    }
    let Ok((target, disabled)) = targets.get(event.entity) else {
        return;
    };
    let Choice::Row(index) = target.choice else {
        return;
    };
    if disabled || state.request != Some(target.request) {
        return;
    }
    let Some(request) = owner
        .selection
        .pending()
        .filter(|request| request.id == target.request)
    else {
        return;
    };
    let Some(row) = request.rows.get(index).filter(|row| row.available) else {
        return;
    };
    let interval = settings.as_ref().map_or_else(
        || bevy::picking::PickingSettings::default().multi_click_interval,
        |settings| settings.multi_click_interval,
    );
    let now = std::time::Instant::now();
    let double = state.last_click.is_some_and(|(request, previous, at)| {
        request == target.request && previous == index && now.duration_since(at) <= interval
    });
    state.last_click = Some((target.request, index, now));
    if !request.training_only() && (double || event.count >= 2) {
        let action = SelectionAction::Play {
            character_id: row.character.character_id.clone(),
            channel_id: state
                .channel
                .and_then(|channel| row.channels.get(channel))
                .map(|channel| channel.id.clone()),
        };
        owner.selection.respond(target.request, action);
        state.last_click = None;
    }
}
