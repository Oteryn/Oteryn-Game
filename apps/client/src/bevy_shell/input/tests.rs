
use super::super::{game_ui::viewport::WorldViewport, input_route::map_pointer};
use super::*;
use oteryn_input_actions::{PointerCoordinate, PointerPosition};
#[test]
fn stationary_cursor_is_remapped_after_viewport_changes() -> Result<(), Box<dyn std::error::Error>>
{
    let mut owner = HostOwner::new(None)?;
    let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    let (w, h) = view.scene().view().viewport_px();
    let (link, _commands, _events) = crate::play::play_channel();
    owner.play = Some(super::super::owner::ActivePlay { view, link });
    let mut viewport = WorldViewport {
        origin: UVec2::new(4, 28),
        size: UVec2::new(w + 80, h + 32),
    };
    let position = PointerPosition::new(PointerCoordinate::new(64)?, PointerCoordinate::new(64)?);
    let first = map_pointer(&owner, viewport, position).ok_or("first cursor projection")?;
    assert_eq!((first.x().get(), first.y().get()), (20, 20));
    viewport.origin.x += 10;
    let shifted = map_pointer(&owner, viewport, position).ok_or("stationary cursor remap")?;
    assert_eq!((shifted.x().get(), shifted.y().get()), (10, 20));
    viewport.origin.x += 100;
    assert!(map_pointer(&owner, viewport, position).is_none());
    Ok(())
}
#[test]
fn the_live_editor_takes_only_the_plain_f10_press() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers};
    let banners = Modifiers::one(Modifier::Control)
        .with(Modifier::Alt)
        .with(Modifier::Shift);
    for (code, state, modifiers, taken) in [
        (67, ButtonState::Pressed, Modifiers::NONE, true),
        (67, ButtonState::Pressed, banners, false),
        (67, ButtonState::Released, Modifiers::NONE, false),
        (68, ButtonState::Pressed, Modifiers::NONE, false),
    ] {
        let event = NormalizedInputEvent::Key {
            code: KeyCode::new(code)?,
            state,
            modifiers,
            repeat: false,
        };
        assert_eq!(live_editor_key(&event), taken, "{event:?}");
    }
    Ok(())
}
#[test]
fn focused_composer_preserves_help_channel_shortcut() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers};
    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        Default::default(),
        vec![],
    );
    owner.play = Some(super::super::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    owner.phase = super::super::owner::Phase::Playing;
    route_keyboard(
        &mut owner,
        NormalizedInputEvent::Key {
            code: KeyCode::new(11)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Control),
            repeat: false,
        },
        false,
        Some(true),
    );
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(
            command,
            crate::combat_input::PlayCommand::ChatPublic(oteryn_session::ChatIntent::OpenRoom(
                oteryn_session::ChatRoom::Help
            ))
        ))
    );
    Ok(())
}
