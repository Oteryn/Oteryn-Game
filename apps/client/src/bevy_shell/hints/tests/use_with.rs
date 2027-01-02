//! A right click while "Use with" waits for its target cancels the crosshair and nothing else.
use super::*;
use oteryn_client_runtime::world_interaction::{Action, Target};
use oteryn_client_ui::world_interaction::menu::Menu;
use oteryn_input_actions::{
    ButtonState, Modifiers, MouseButton, NormalizedInputEvent, PointerCoordinate, PointerDelta,
    PointerMotion, PointerPosition,
};

/// A right click on the player's own tile, where the fixture's creature stands.
pub(super) fn right_click(app: &mut App) -> TestResult {
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    let view = owner.play.as_ref().ok_or("play")?.view.scene().view();
    let [x, y] = view.tile_to_screen(oteryn_renderer::TileCoord::new(100, 100));
    let button = |state| NormalizedInputEvent::MouseButton {
        button: MouseButton::SECONDARY,
        state,
        modifiers: Modifiers::NONE,
    };
    let moved = NormalizedInputEvent::PointerMoved {
        position: PointerPosition::new(
            PointerCoordinate::new(x as i32 + 1)?,
            PointerCoordinate::new(y as i32 + 1)?,
        ),
        motion: PointerMotion::new(PointerDelta::new(0)?, PointerDelta::new(0)?),
    };
    owner.route_input(&[moved, button(ButtonState::Pressed)], false);
    owner.route_input(&[button(ButtonState::Released)], false);
    app.update();
    Ok(())
}

/// Lets "Use with" wait for its target, and returns the commands of the new session.
pub(super) fn aim(
    app: &mut App,
) -> TestResult<tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>> {
    let (link, commands, outbox) = play_channel();
    let item = oteryn_session::ItemEntry {
        appearance_id: 3160,
        handle: 12.try_into()?,
        item_definition_ref: 3160.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    };
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(oteryn_session::CharacterInventory {
            entries: vec![item],
            ..default()
        }),
        None,
        false,
        false,
    );
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.link = link;
        let menu = Menu::new(Target::Item(item.handle), true, false).with_targeting(true);
        assert!(
            play.view
                .world_context_choose(&play.link, &menu, Action::UseWith)
        );
    }
    app.update();
    Ok(commands)
}

#[test]
fn a_right_click_drops_the_use_with_crosshair_without_a_context_menu() -> TestResult {
    let mut app = fixture(0)?;
    let mut commands = aim(&mut app)?;
    assert_eq!(cursor(&mut app)?, SystemCursorIcon::Crosshair);

    right_click(&mut app)?;
    assert_eq!(cursor(&mut app)?, SystemCursorIcon::Default);
    {
        let owner = app.world().non_send::<HostOwner>();
        assert!(!owner.play.as_ref().ok_or("play")?.link.use_with_armed());
        assert!(!owner.dialogs.active(), "the context menu stays closed");
    }
    assert!(commands.try_recv().is_err(), "nothing is used");

    // The same click opens the menu once nothing is armed.
    right_click(&mut app)?;
    assert!(app.world().non_send::<HostOwner>().dialogs.active());
    Ok(())
}
