use super::message_menu_fixture;

fn activate_log_action(
    app: &mut bevy::prelude::App,
    label: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    use super::super::*;
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == label).then_some(parent.parent()))
        .ok_or_else(|| format!("Missing chat menu action {label}"))?;
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity });
    app.update();
    Ok(())
}

fn open_save_as(
    app: &mut bevy::prelude::App,
) -> Result<bevy::prelude::Entity, Box<dyn std::error::Error>> {
    use super::super::*;
    use bevy::{
        picking::{
            backend::HitData,
            events::Pointer,
            pointer::{Location, PointerButton, PointerId},
        },
        text::TextReadWriteMode,
    };
    let row = app
        .world_mut()
        .query::<(Entity, &EditableText, &TextReadWriteMode)>()
        .iter(app.world())
        .find_map(|(entity, text, mode)| {
            (text.value().to_string().contains("select this message")
                && *mode == TextReadWriteMode::ReadOnly)
                .then_some(entity)
        })
        .ok_or("message row")?;
    app.world_mut().trigger(PointerClick {
        entity: row,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 1000,
                    height: 600,
                },
                position: Vec2::new(200., 100.),
            },
        ),
        button: PointerButton::Secondary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    app.update();
    activate_log_action(app, "Save Messages As…")?;
    app.world()
        .resource::<InputFocus>()
        .get()
        .ok_or_else(|| "focused log path".into())
}

fn wait_for_log_export(app: &bevy::prelude::App) -> Result<(), Box<dyn std::error::Error>> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let owner = app.world().non_send::<super::super::HostOwner>();
        let feedback = owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .chat_panel()
            .feedback;
        if feedback.as_deref() == Some("Channel log written") {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err(format!("Channel log did not finish: {feedback:?}").into());
        }
        std::thread::yield_now();
    }
}

#[test]
fn message_menu_exports_to_chosen_path_with_append_or_overwrite()
-> Result<(), Box<dyn std::error::Error>> {
    use super::super::*;

    let mut app = message_menu_fixture()?;
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("chosen-channel.txt");
    let path_text = path.to_str().ok_or("UTF-8 path")?;

    for (action, expected_count) in [("Append", 1), ("Append", 2), ("Overwrite", 1)] {
        let focused = open_save_as(&mut app)?;
        let mut editor = app
            .world_mut()
            .get_mut::<EditableText>(focused)
            .ok_or("log path editor")?;
        set_text(&mut editor, path_text);
        activate_log_action(&mut app, action)?;
        wait_for_log_export(&app)?;
        assert_eq!(
            std::fs::read_to_string(&path)?
                .matches("select this message")
                .count(),
            expected_count,
        );
    }
    Ok(())
}

#[test]
fn overwrite_waits_for_queued_path_edits_and_paste() -> Result<(), Box<dyn std::error::Error>> {
    use super::super::*;
    use bevy::text::TextEdit;
    use std::{
        io::Write,
        sync::{Arc, Mutex},
    };

    let mut app = message_menu_fixture()?;
    let directory = tempfile::tempdir()?;
    let previous = directory.path().join("previous.log");
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .chat_save_log(&previous, true)?;
    std::fs::OpenOptions::new()
        .append(true)
        .open(&previous)?
        .write_all(b"previous log")?;
    let original = std::fs::read(&previous)?;
    for paste in [false, true] {
        let suffix = if paste { ".pasted" } else { ".edited" };
        let destination = directory.path().join(format!("previous.log{suffix}"));
        let focused = open_save_as(&mut app)?;
        let clipboard = Arc::new(Mutex::new(None));
        {
            let mut editor = app
                .world_mut()
                .get_mut::<EditableText>(focused)
                .ok_or("editor")?;
            set_text(&mut editor, previous.to_str().ok_or("UTF-8 path")?);
            if !paste {
                editor.queue_edit(TextEdit::Insert(suffix.into()));
            }
        }
        if paste {
            app.update();
            app.world_mut()
                .get_mut::<EditableText>(focused)
                .ok_or("editor")?
                .pending_paste = Some(bevy::clipboard::ClipboardRead::Pending(Arc::clone(
                &clipboard,
            )));
        }
        activate_log_action(&mut app, "Overwrite")?;
        if paste {
            assert!(!destination.exists());
            assert!(app.world().get::<EditableText>(focused).is_some());
            *clipboard.lock().map_err(|_| "clipboard lock")? = Some(Ok(suffix.into()));
            app.update();
        }
        wait_for_log_export(&app)?;
        assert_eq!(std::fs::read(&previous)?, original);
        assert!(std::fs::read_to_string(destination)?.contains("select this message"));
    }
    Ok(())
}

#[test]
fn failed_path_paste_cancels_overwrite_and_keeps_save_as_open()
-> Result<(), Box<dyn std::error::Error>> {
    use super::super::*;
    use bevy::clipboard::{ClipboardError, ClipboardRead};
    use std::sync::{Arc, Mutex};

    let mut app = message_menu_fixture()?;
    let directory = tempfile::tempdir()?;
    let previous = directory.path().join("previous.log");
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .chat_save_log(&previous, true)?;
    let original = b"previous private log";
    std::fs::write(&previous, original)?;

    let focused = open_save_as(&mut app)?;
    let clipboard = Arc::new(Mutex::new(None));
    {
        let mut editor = app
            .world_mut()
            .get_mut::<EditableText>(focused)
            .ok_or("editor")?;
        set_text(&mut editor, previous.to_str().ok_or("UTF-8 path")?);
        editor.pending_paste = Some(ClipboardRead::Pending(Arc::clone(&clipboard)));
    }
    activate_log_action(&mut app, "Overwrite")?;
    assert!(app.world().get::<EditableText>(focused).is_some());

    *clipboard.lock().map_err(|_| "clipboard lock")? =
        Some(Err(ClipboardError::ContentNotAvailable));
    app.update();
    app.update();

    let editor = app
        .world()
        .get::<EditableText>(focused)
        .ok_or("Save As closed after failed paste")?;
    assert!(editor.pending_paste.is_none());
    assert_eq!(app.world().resource::<InputFocus>().get(), Some(focused));
    assert_eq!(std::fs::read(&previous)?, original);
    Ok(())
}
