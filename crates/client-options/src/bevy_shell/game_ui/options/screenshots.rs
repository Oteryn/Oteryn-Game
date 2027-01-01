//! Screenshot destination edits use the same scoped Apply/OK/Cancel owner as other options.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{
    text::EditableText,
    ui_widgets::{Activate, TextInput},
};

#[derive(Component)]
pub struct Folder(pub String);

pub fn build(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    draft: &crate::play::ReferencePreferences,
) {
    let label = commands.spawn(source::text(
        "F12 saves a BMP of the window. Folder: absolute path, or empty for the default Oteryn/screenshots folder. Then click Use folder.",
        source::font(skins.font.clone(), false),
    )).id();
    let field = commands
        .spawn((
            Folder(draft.screenshots.effective().directory),
            TextInput,
            EditableText::new(draft.screenshots.effective().directory),
            source::font(skins.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            bevy::text::TextCursorStyle::default(),
            bevy::input_focus::tab_navigation::TabIndex(0),
            Name::new("screenshots.folder"),
            sheet::styled_as(
                "options.field",
                Node {
                    width: percent(100.),
                    ..default()
                },
            ),
            BackgroundColor(Color::srgb(0.1, 0.1, 0.1)),
        ))
        .id();
    let button = commands
        .spawn((
            source::button(skins.buttons.clone(), 100.),
            Name::new("screenshots.use-folder"),
        ))
        .observe(use_folder)
        .id();
    let open = section::action(
        commands,
        parent,
        skins,
        "Open screenshots folder",
        170.,
        "screenshots.open-folder",
        false,
    );
    commands.entity(open).observe(open_folder);
    let caption = commands
        .spawn(source::button_caption("Use folder", skins.font.clone()))
        .id();
    commands.entity(button).add_child(caption);
    commands
        .entity(parent)
        .add_children(&[label, field, button]);
    section::label(
        commands,
        parent,
        skins,
        oteryn_client_ui::tr!(
            "The backlog holds at most 64 MiB of frames, about 8 at 1920x1080 and 2 at 4K."
        ),
    );
}
#[derive(Resource, Default)]
pub struct FolderLaunch(pub Option<(u64, bevy_tasks::Task<std::io::Result<()>>)>);

pub fn project(
    mut owner: NonSendMut<HostOwner>,
    mut launch: ResMut<FolderLaunch>,
    mut fields: Query<(&mut Folder, &mut EditableText)>,
) {
    if let Some((generation, task)) = &mut launch.0
        && let Some(result) = bevy_tasks::futures::check_ready(task)
    {
        if *generation == owner.generation()
            && let Err(error) = result
        {
            owner.settings.feedback = format!("Could not open screenshots folder: {error}");
        }
        launch.0 = None;
    }
    let Some(draft) = owner.preferences_draft() else {
        return;
    };
    let directory = draft.screenshots.effective().directory;
    for (mut held, mut field) in &mut fields {
        if held.0 != directory {
            field.editor_mut().set_text(&directory);
            held.0.clone_from(&directory);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Resource)]
pub struct FolderOpener(pub fn(&std::path::Path) -> std::io::Result<()>);

fn open_folder(
    event: On<Activate>,
    owner: NonSend<HostOwner>,
    state: Res<OptionsState>,
    guard: ModalGuard,
    mut launch: ResMut<FolderLaunch>,
    #[cfg(any(test, feature = "test-support"))] opener: Option<Res<FolderOpener>>,
) {
    if launch.0.is_some()
        || !section::editable(&owner, &state, &guard, event.entity, Page::Screenshots)
    {
        return;
    }
    let directory = owner.settings.preferences.screenshots.effective().directory;
    #[cfg(any(test, feature = "test-support"))]
    let opener = opener.map(|opener| opener.0);
    let task = bevy_tasks::IoTaskPool::get().spawn(async move {
        let folder =
            crate::play::screenshot::screenshot_directory(std::path::Path::new(&directory))?;
        crate::play::screenshot::ensure_screenshot_directory(&folder)?;
        #[cfg(any(test, feature = "test-support"))]
        if let Some(open) = opener {
            return open(&folder);
        }
        let mut command = crate::bevy_shell::diagnostics::folder_command(&folder);
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        crate::bevy_shell::diagnostics::launch_folder(command).await
    });
    launch.0 = Some((owner.generation(), task));
}

#[cfg(all(test, unix))]
#[test]
fn folder_launcher_releases_io_worker_while_browser_is_open()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{os::unix::net::UnixStream, process::Command, time::Duration};
    let (reader, writer) = UnixStream::pair()?;
    let mut command = Command::new("cat");
    command
        .stdin(std::os::fd::OwnedFd::from(reader))
        .stdout(std::process::Stdio::null());
    let pool = bevy_tasks::TaskPoolBuilder::new().num_threads(1).build();
    let (started, signal) = std::sync::mpsc::channel();
    let browser = pool.spawn(async move {
        let _ = started.send(());
        crate::bevy_shell::diagnostics::launch_folder(command).await
    });
    signal.recv_timeout(Duration::from_secs(5))?;
    let (done, signal) = std::sync::mpsc::channel();
    pool.spawn(async move {
        let _ = done.send(());
    })
    .detach();
    let progress = signal.recv_timeout(Duration::from_secs(2));
    drop(writer);
    bevy_tasks::block_on(browser)?;
    progress?;
    Ok(())
}
pub fn use_folder(
    event: On<Activate>,
    fields: Query<&EditableText, With<Folder>>,
    mut owner: NonSendMut<HostOwner>,
    state: Res<OptionsState>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity)
        || state.page != Page::Screenshots
        || state.generation != Some(owner.generation())
        || top_server_dialog(&owner)
    {
        return;
    }
    let Ok(field) = fields.single() else {
        return;
    };
    owner.edit_preferences(|draft| {
        draft.screenshots.directory = field.value().to_string();
        draft.screenshots.folder = field.value().to_string();
    });
}
