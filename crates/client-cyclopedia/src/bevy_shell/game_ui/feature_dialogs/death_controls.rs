//! Consent belongs to the displayed death and the admitted session.
use super::*;
use std::time::Duration;

/// The reference enters the game again this long after the death (`scheduleReconnect`).
const AUTO_RECONNECT: Duration = Duration::from_secs(2);
#[derive(Component)]
pub(super) struct Panel;
#[derive(Component)]
pub struct Control {
    generation: u64,
    death: u64,
    leave: bool,
}
pub(super) fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    panels: Query<Entity, With<Panel>>,
    controls: Query<Entity, With<Control>>,
    mut previous: Local<Option<(u64, u64)>>,
) {
    let key = owner
        .play
        .as_ref()
        .filter(|p| p.view.death_window_text().is_some())
        .map(|p| (owner.generation(), p.link.screenshot_facts().deaths));
    if *previous == key {
        return;
    }
    for entity in &controls {
        commands.entity(entity).despawn();
    }
    *previous = key;
    let (Some((generation, death)), Ok(parent)) = (key, panels.single()) else {
        return;
    };
    for (leave, caption) in [(false, tr!("Ok")), (true, tr!("Cancel"))] {
        let button = commands
            .spawn((
                Name::new(if leave { "death.cancel" } else { "death.ok" }),
                source::button(skins.buttons.clone(), 100.),
                Control {
                    generation,
                    death,
                    leave,
                },
            ))
            .observe(activate)
            .id();
        let text = commands
            .spawn(source::button_caption(caption, skins.font.clone()))
            .id();
        commands.entity(button).add_child(text);
        commands.entity(parent).add_child(button);
    }
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    mut owner: NonSendMut<HostOwner>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    // The guard already fences what lies above; a dialog under the death window locks nothing.
    if control.generation != owner.generation() {
        return;
    }
    let Some(play) = &mut owner.play else {
        return;
    };
    if play.link.server_modal_active()
        || play.view.death_window_text().is_none()
        || control.death != play.link.screenshot_facts().deaths
    {
        return;
    }
    if control.leave {
        leave_play(&mut owner);
    } else {
        play.view.accept_death(&play.link);
    }
}
/// With Auto Reconnect on, the death window accepts by itself after two seconds.
pub(super) fn auto_reconnect(
    mut owner: NonSendMut<HostOwner>,
    time: Res<Time<Real>>,
    mut since: Local<Option<((u64, u64), Duration)>>,
) {
    let key = owner
        .play
        .as_ref()
        .filter(|play| play.view.death_window_text().is_some())
        .map(|play| (owner.generation(), play.view.death_sequence()));
    let Some(key) = key else {
        *since = None;
        return;
    };
    let now = time.elapsed();
    let died = match *since {
        Some((death, died)) if death == key => died,
        _ => {
            *since = Some((key, now));
            now
        }
    };
    if now.saturating_sub(died) >= AUTO_RECONNECT
        && owner.settings.preferences.game_window.auto_reconnect
        && let Some(play) = &mut owner.play
    {
        play.view.accept_death(&play.link);
    }
}
