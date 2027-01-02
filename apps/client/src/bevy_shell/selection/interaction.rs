//! Character picker input: button activation, Escape and row clicks.
use super::*;

pub(super) fn activate(
    event: On<Activate>,
    choices: Query<(&Target, Has<InteractionDisabled>, Option<&Stage>)>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<PickerState>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok((target, disabled, stage)) = choices.get(event.entity) else {
        return;
    };
    if disabled
        || state.request != Some(target.request)
        || stage.copied().unwrap_or(Stage::Characters) != state.route.stage
    {
        return;
    }
    if let Some(req) = owner
        .selection
        .topology_pending()
        .filter(|r| r.id == target.request)
    {
        match target.choice {
            Choice::Route(e) => {
                state.pick_directory(req, e);
                return;
            }
            Choice::Cancel => {
                owner.cancel_login();
                return;
            }
            Choice::Next => {
                if let Some(&Entry::Channel(i, j)) =
                    state.route.channels.get(state.route.channel_cursor)
                {
                    owner.selection.respond_topology(target.request, i, j);
                }
                return;
            }
            _ => {}
        }
    }
    let Some(request) = owner
        .selection
        .pending()
        .filter(|request| request.id == target.request)
    else {
        return;
    };
    let action = match target.choice {
        Choice::Row(index) if state.route.stage == Stage::Characters => {
            state.select_row(index, &request.rows);
            None
        }
        Choice::Route(entry) => {
            state.choose(entry, &request.rows);
            None
        }
        Choice::Next => {
            if realm_view::blocked(request.id, state.route.channel.as_deref()) {
                return;
            }
            state.proceed(&request.rows);
            None
        }
        Choice::Channel | Choice::Back => {
            // A fixed list holds one World and Channel: the chooser shows the others.
            (!state.back(&request.rows) && state.route.fixed).then_some(SelectionAction::Worlds)
        }
        Choice::Row(_) => None,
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
        Choice::Pin(index) => {
            let id = request
                .rows
                .get(index)
                .map(|row| row.character.character_id.clone());
            // `project` compares the saved pins with the list and reorders it.
            if let Some(id) = id {
                owner.settings.toggle_pinned_character(&id);
            }
            return;
        }
        Choice::Sort(column) => {
            // `project` compares the saved order with the list and reorders it.
            sort::press(&mut owner, column);
            return;
        }
        Choice::Account => Some(SelectionAction::AccountServices),
        Choice::Create => Some(SelectionAction::Create),
        Choice::Refresh => Some(SelectionAction::Refresh),
        Choice::Cancel => Some(SelectionAction::Cancel),
    };
    if let Some(action) = action {
        if matches!(action, SelectionAction::Cancel) {
            owner.cancel_picker(target.request);
        } else {
            let play = matches!(action, SelectionAction::Play { .. });
            let _accepted = owner.selection.respond(target.request, action);
            if play && _accepted {
                owner.automation_mark(crate::automation::trace::Milestone::CharacterSelected);
            }
        }
    }
    state.revision = state.revision.wrapping_add(1);
}

/// Escape replies through the same request identity as the Cancel button.
pub(in crate::bevy_shell) fn keyboard(
    mut commands: Commands,
    menus: Query<(Entity, &Node), With<crate::bevy_shell::login::help::HelpMenu>>,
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
        if let Some(request) = owner
            .selection
            .topology_pending()
            .filter(|r| state.request == Some(r.id))
        {
            match key.key_code {
                KeyCode::ArrowDown => state.browse_directory(true, request),
                KeyCode::ArrowUp => state.browse_directory(false, request),
                KeyCode::Escape => owner.cancel_login(),
                _ => {}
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
            if crate::bevy_shell::login::help::dismiss(&mut commands, &menus) {
                continue;
            }
            let id = request.id;
            if state.back(&request.rows) {
                state.revision = state.revision.wrapping_add(1);
            } else {
                owner.cancel_picker(id);
            }
            continue;
        }
        if state.welcome {
            continue;
        }
        let forward = match key.key_code {
            KeyCode::ArrowDown => true,
            KeyCode::ArrowUp => false,
            _ => continue,
        };
        if state.route.stage != Stage::Characters {
            state.browse(forward, &request.rows);
            state.revision = state.revision.wrapping_add(1);
            continue;
        }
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
            state.select_row(next, &request.rows);
            state.reveal_selection = true;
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
    if state.route.stage != Stage::Characters || !state.order.contains(&index) {
        return;
    }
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
            channel_id: state.route.channel.clone(),
        };
        owner.selection.respond(target.request, action);
        state.last_click = None;
    }
}
