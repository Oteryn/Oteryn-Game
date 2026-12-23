//! A line retyped while a send is in flight is kept whole.
use super::super::{ChatState, Field, HostOwner};
use super::*;
use bevy::{ecs::system::RunSystemOnce, prelude::*, text::EditableText};

#[test]
fn a_retyped_line_starting_with_the_sent_text_is_kept() -> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        ChatRoomSet::default(),
        Vec::new(),
    );
    let mut host = HostOwner::new(None)?;
    host.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let generation = host.generation();
    let mut app = App::new();
    app.init_resource::<bevy::input_focus::InputFocus>()
        .insert_non_send(host)
        .insert_resource(ChatState {
            generation: Some(generation),
            ..Default::default()
        });
    let editor = app
        .world_mut()
        .spawn((Field::Message, EditableText::new("hello")))
        .id();
    app.world_mut()
        .resource_mut::<bevy::input_focus::InputFocus>()
        .set(editor, bevy::input_focus::FocusCause::Navigated);
    enter(&mut app)?;
    let sent = std::iter::from_fn(|| commands.try_recv().ok())
        .find_map(|command| match command {
            PlayCommand::ChatComposer(intent, completion) => Some((intent, completion)),
            _ => None,
        })
        .ok_or("chat send")?;
    // The player selects all and starts a new line while the send is in flight.
    for typed in ["h", "hello again"] {
        super::super::set_text(
            app.world_mut()
                .get_mut::<EditableText>(editor)
                .as_deref_mut()
                .ok_or("editor")?,
            typed,
        );
        app.world_mut()
            .run_system_once(super::super::submission::finish_history)
            .map_err(|error| format!("chat result projection: {error:?}"))?;
    }
    answer_composer(&app, &sent, oteryn_session::ChatDisposition::Ok)?;
    app.world_mut()
        .run_system_once(super::super::submission::finish_history)
        .map_err(|error| format!("chat result projection: {error:?}"))?;
    assert_eq!(
        app.world()
            .get::<EditableText>(editor)
            .ok_or("editor")?
            .value(),
        "hello again"
    );
    Ok(())
}
