//! Opt-in, bounded public UI observation for OS-driven acceptance checks.
use super::{
    game_ui::{
        LocksInput,
        actions::editor::{EditorState, kinds::EditorKind},
        modal::CapturesKeys,
    },
    login::{LoginControl, LoginField},
    owner::{GraphicsDraft, HostOwner, Phase},
    selection::PickerControl,
    ui::Control,
};
use bevy::{ecs::system::SystemParam, prelude::*, window::PrimaryWindow};
use serde::Serialize;
use std::{
    collections::VecDeque,
    path::PathBuf,
    time::{Duration, Instant},
};

mod local_state;
#[cfg(test)]
mod local_state_tests;
mod named;

const MAX_PENDING_MANUAL_CAPTURES: usize = 4;
const MANUAL_CAPTURE_WAIT: Duration = Duration::from_secs(2);

pub(super) enum ManualCapture {
    Audit(PathBuf),
    Player(super::screenshots::PlayerCapture),
}

pub(super) struct QueuedCapture {
    generation: u64,
    deadline: Instant,
    request: ManualCapture,
}

/// F12 alone, unless the player gave it to an action: with Ctrl, Alt or Shift it opens other
/// windows.
fn takes_screenshot(owner: &HostOwner, keys: &ButtonInput<KeyCode>) -> bool {
    let chat = owner
        .play
        .as_ref()
        .is_some_and(|play| play.link.preference_chat_open());
    !keys.any_pressed([
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
        KeyCode::AltLeft,
        KeyCode::AltRight,
        KeyCode::ShiftLeft,
        KeyCode::ShiftRight,
        KeyCode::SuperLeft,
        KeyCode::SuperRight,
    ]) && !owner.settings.preferences.chosen_key("F12", chat)
}

type WaitsForKey = Or<(With<CapturesKeys>, With<LocksInput>)>;

/// The windows that wait for the key of an action: the pressed key is only their answer.
#[derive(SystemParam)]
pub(super) struct KeyCapture<'w, 's> {
    windows: Query<'w, 's, (), WaitsForKey>,
    editor: Option<Res<'w, EditorState>>,
}
impl KeyCapture<'_, '_> {
    pub(super) fn active(&self) -> bool {
        !self.windows.is_empty()
            || self
                .editor
                .as_ref()
                .is_some_and(|editor| editor.active() && editor.kind == EditorKind::Hotkey)
    }
}

/// F12 captures the rendered window; explicit audit mode keeps its diagnostic PNG path.
#[allow(
    clippy::too_many_arguments,
    reason = "The input and capture systems share the F12 entry point"
)]
pub(super) fn capture_on_key(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    capture: KeyCapture,
    output: Res<AuditOutput>,
    mut owner: NonSendMut<HostOwner>,
    viewport: Res<super::game_ui::viewport::WorldViewport>,
    mut automatic: Local<super::screenshots::AutomaticState>,
    mut manual_pending: Local<VecDeque<QueuedCapture>>,
    captures: Query<Entity, With<bevy::render::view::screenshot::Screenshot>>,
    clock: Res<Time<Real>>,
    mut writes: NonSendMut<super::screenshots::Writes>,
) {
    writes.poll(&mut owner);
    let occupied = !captures.is_empty();
    let generation = owner.generation();
    let now = clock.last_update().unwrap_or(clock.startup());
    manual_pending.retain(|queued| queued.generation == generation);
    let mut expired = false;
    while manual_pending
        .front()
        .is_some_and(|queued| now >= queued.deadline)
    {
        manual_pending.pop_front();
        expired = true;
    }
    let pressed =
        keys.just_pressed(KeyCode::F12) && !capture.active() && takes_screenshot(&owner, &keys);
    let rejected =
        pressed && (manual_pending.len() >= MAX_PENDING_MANUAL_CAPTURES || writes.is_full());
    if pressed && !rejected {
        let request = if let Some(path) = &output.path {
            ManualCapture::Audit(path.with_extension("png"))
        } else {
            let preferences = owner.settings.preferences.screenshots.effective();
            ManualCapture::Player(super::screenshots::PlayerCapture {
                directory: preferences.directory,
                game_only: preferences.game_only,
                backlog: owner.play.is_some() && preferences.backlog_frames > 0,
            })
        };
        manual_pending.push_back(QueuedCapture {
            generation,
            deadline: now + MANUAL_CAPTURE_WAIT,
            request,
        });
    }
    let manual_batch = match manual_pending.front().map(|queued| &queued.request) {
        Some(ManualCapture::Player(request))
            if request.backlog
                && owner.play.is_some()
                && request.game_only
                    == owner.settings.preferences.screenshots.effective().game_only =>
        {
            Some(request)
        }
        _ => None,
    };
    let readback = super::screenshots::observe(
        &mut commands,
        &mut owner,
        *viewport,
        &mut automatic,
        occupied,
        &clock,
        &mut writes,
        manual_batch,
    );
    if !occupied && !writes.is_full() && (manual_batch.is_none() || readback.is_some()) {
        let batch_scheduled = manual_batch.is_some();
        match manual_pending
            .pop_front()
            .map(|queued| (queued.generation, queued.request))
        {
            Some((generation, ManualCapture::Audit(path))) => {
                super::screenshots::request_audit(&mut commands, readback, generation, path);
            }
            Some((generation, ManualCapture::Player(request))) if !batch_scheduled => {
                super::screenshots::request(
                    &mut commands,
                    readback,
                    &mut owner,
                    generation,
                    request,
                    *viewport,
                );
            }
            _ => {}
        }
    }
    if rejected {
        owner.report_failure("Screenshot failed: capture queue is full".into());
    } else if expired {
        owner.report_failure("Screenshot failed: timed out waiting for capture".into());
    }
}
#[derive(Resource)]
pub(super) struct AuditOutput {
    path: Option<PathBuf>,
    last: Vec<u8>,
    error_reported: bool,
    update: u64,
}
impl AuditOutput {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            last: Vec::new(),
            error_reported: false,
            update: 0,
        }
    }
}
#[derive(Serialize)]
struct Bounds {
    id: String,
    bounds_physical: [f32; 4],
    bounds_logical: [f32; 4],
    enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    text_metrics: Option<TextMetrics>,
}
#[derive(Serialize)]
struct TextMetrics {
    focused: bool,
    characters: usize,
    glyphs: usize,
    visible: bool,
}
#[derive(Serialize)]
struct PlayObservation {
    generation: u64,
    map_center: (i32, i32, i16),
    last_step: Option<crate::play::StepReceipt>,
}
#[derive(Serialize)]
struct Snapshot<'a> {
    schema: &'static str,
    update: u64,
    lifecycle: Phase,
    generation: u64,
    login_visible: bool,
    login_pending: bool,
    login_feedback: &'a str,
    selection_pending: bool,
    character_scoped: bool,
    play_observation: Option<PlayObservation>,
    local_state: local_state::LocalState,
    accepted: GraphicsDraft,
    draft: Option<GraphicsDraft>,
    feedback: &'a str,
    status: &'a str,
    window_mode: String,
    present_mode: String,
    window_physical: [u32; 2],
    scale_factor: f32,
    controls: Vec<Bounds>,
}
// ECS component queries expose bounds only, never connection-field contents.
#[allow(clippy::type_complexity)]
pub(super) fn write(
    owner: NonSend<HostOwner>,
    mut output: ResMut<AuditOutput>,
    window: Query<&Window, With<PrimaryWindow>>,
    controls: Query<(
        &Control,
        &ComputedNode,
        &UiGlobalTransform,
        Has<bevy::ui::InteractionDisabled>,
    )>,
    login_controls: Query<
        (
            Entity,
            Option<&LoginField>,
            Option<&LoginControl>,
            &ComputedNode,
            &UiGlobalTransform,
            Has<bevy::ui::InteractionDisabled>,
            Option<&bevy::text::EditableText>,
            Option<&bevy::text::TextLayoutInfo>,
            Option<&InheritedVisibility>,
        ),
        Or<(With<LoginField>, With<LoginControl>)>,
    >,
    picker_controls: Query<(
        &PickerControl,
        &ComputedNode,
        &UiGlobalTransform,
        Has<bevy::ui::InteractionDisabled>,
    )>,
    named: named::NamedControls,
) {
    // Native drivers wait for picking/layout updates. Disabled without --ui-audit.
    if output.path.is_some() {
        output.update = output.update.saturating_add(1);
    }
    let Some(path) = &output.path else {
        return;
    };
    let Ok(window) = window.single() else {
        return;
    };
    let mut bounds = named.bounds(window.scale_factor());
    for (control, node, transform, disabled) in &controls {
        let dialog_control = matches!(
            control,
            Control::Fullscreen
                | Control::Vsync
                | Control::IntegerScaling
                | Control::Apply
                | Control::Ok
                | Control::Cancel
        );
        if dialog_control && named.full_options() {
            continue;
        }
        if dialog_control != owner.draft().is_some() || node.size().min_element() <= 0. {
            continue;
        }
        let min = transform.translation - node.size() / 2.;
        let physical = [min.x, min.y, node.size().x, node.size().y];
        bounds.push(Bounds {
            id: control.id().into(),
            bounds_physical: physical,
            bounds_logical: physical.map(|v| v / window.scale_factor()),
            enabled: !disabled,
            text_metrics: None,
        });
    }
    if owner.login.visible && owner.selection.pending().is_none() {
        for (entity, field, control, node, transform, disabled, editable, layout, visibility) in
            &login_controls
        {
            let id = field
                .map(LoginField::id)
                .or_else(|| control.map(|control| control.id()));
            if let Some(id) = id
                && node.size().min_element() > 0.
            {
                let min = transform.translation - node.size() / 2.;
                let physical = [min.x, min.y, node.size().x, node.size().y];
                bounds.push(Bounds {
                    id: id.into(),
                    bounds_physical: physical,
                    bounds_logical: physical.map(|v| v / window.scale_factor()),
                    enabled: !disabled,
                    // Public connection fields only: expose counts, never field contents.
                    text_metrics: editable.map(|text| TextMetrics {
                        focused: named.focus() == Some(entity),
                        characters: text.value().chars().count(),
                        glyphs: layout.map_or(0, |layout| layout.glyphs.len()),
                        visible: visibility.is_some_and(|visibility| visibility.get()),
                    }),
                });
            }
        }
    }
    if let Some(request) = owner.selection.pending() {
        for (control, node, transform, disabled) in &picker_controls {
            if control.request_id == request.id && node.size().min_element() > 0. {
                let min = transform.translation - node.size() / 2.;
                let physical = [min.x, min.y, node.size().x, node.size().y];
                bounds.push(Bounds {
                    id: control.id.clone(),
                    bounds_physical: physical,
                    bounds_logical: physical.map(|v| v / window.scale_factor()),
                    enabled: !disabled,
                    text_metrics: None,
                });
            }
        }
    }
    // Stable sorting keeps source-named controls ahead of any legacy duplicate.
    bounds.sort_by(|a, b| a.id.cmp(&b.id));
    bounds.dedup_by(|a, b| a.id == b.id);
    let snapshot = Snapshot {
        schema: "oteryn.bevy-ui-audit.v1",
        update: output.update,
        lifecycle: owner.phase,
        generation: owner.generation(),
        login_visible: owner.login.visible,
        login_pending: owner.login.form.pending(),
        login_feedback: owner.login.form.message(),
        selection_pending: owner.selection.pending().is_some(),
        character_scoped: owner.settings.character_scope().is_some(),
        play_observation: owner.play.as_ref().map(|play| PlayObservation {
            generation: owner.generation(),
            map_center: play.view.map_center(),
            last_step: play.view.step_receipt(),
        }),
        local_state: local_state::LocalState::read(&owner, &named),
        accepted: owner.accepted(),
        draft: owner.draft(),
        feedback: &owner.settings.feedback,
        status: &owner.status,
        window_mode: format!("{:?}", window.mode),
        present_mode: format!("{:?}", window.present_mode),
        window_physical: [window.physical_width(), window.physical_height()],
        scale_factor: window.scale_factor(),
        controls: bounds,
    };
    let Ok(bytes) = serde_json::to_vec_pretty(&snapshot) else {
        return;
    };
    if bytes == output.last {
        return;
    }
    let result = (|| -> std::io::Result<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension("audit-next");
        std::fs::write(&temporary, &bytes)?;
        std::fs::rename(temporary, path)
    })();
    match result {
        Ok(()) => {
            output.last = bytes;
            output.error_reported = false;
        }
        Err(error) if !output.error_reported => {
            eprintln!("UI audit could not be written: {error}");
            output.error_reported = true;
        }
        Err(_) => {}
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod screenshot_tests {
    use super::*;
    #[test]
    fn ordinary_f12_requests_window_capture_without_audit() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut app = App::new();
        app.insert_non_send(HostOwner::new(None)?)
            .insert_resource(AuditOutput::new(None))
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Time<Real>>()
            .init_resource::<super::super::game_ui::viewport::WorldViewport>()
            .init_non_send::<super::super::screenshots::Writes>()
            .add_systems(Update, capture_on_key);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::F12);
        app.update();
        let count = app
            .world_mut()
            .query::<&bevy::render::view::screenshot::Screenshot>()
            .iter(app.world())
            .count();
        assert_eq!(count, 1, "ordinary F12 must capture without --ui-audit");
        Ok(())
    }

    #[test]
    fn f12_of_an_action_takes_no_screenshot() -> Result<(), Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::F12);
        assert!(takes_screenshot(&owner, &keys));
        keys.press(KeyCode::ShiftLeft);
        assert!(!takes_screenshot(&owner, &keys), "Shift+F12 is another key");
        keys.release(KeyCode::ShiftLeft);
        owner.settings.preferences.rebind("audio-up", "F12")?;
        assert!(!takes_screenshot(&owner, &keys), "the player's louder key");
        Ok(())
    }

    #[test]
    fn f12_as_a_hotkey_or_its_answer_takes_no_screenshot() -> Result<(), Box<dyn std::error::Error>>
    {
        for (modifier, capturing) in [(Some(KeyCode::ShiftLeft), false), (None, true)] {
            let mut app = App::new();
            app.insert_non_send(HostOwner::new(None)?)
                .insert_resource(AuditOutput::new(None))
                .init_resource::<ButtonInput<KeyCode>>()
                .init_resource::<Time<Real>>()
                .init_resource::<super::super::game_ui::viewport::WorldViewport>()
                .init_resource::<EditorState>()
                .init_non_send::<super::super::screenshots::Writes>()
                .add_systems(Update, capture_on_key);
            if capturing {
                app.world_mut()
                    .resource_mut::<EditorState>()
                    .open_hotkey(0, 0);
            }
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            if let Some(modifier) = modifier {
                keys.press(modifier);
            }
            keys.press(KeyCode::F12);
            app.update();
            let count = app
                .world_mut()
                .query::<&bevy::render::view::screenshot::Screenshot>()
                .iter(app.world())
                .count();
            assert_eq!(count, 0, "{modifier:?}, capturing {capturing}");
        }
        Ok(())
    }
}
