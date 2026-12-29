//! The cursors of the player's own folder, with pictures made here.
use super::*;
use crate::{
    bevy_shell::local_art::{Art, LocalArt, tests::write},
    play::{MouseScheme, PointerAction},
};

const ATTACK: Art = Art::new("cursors/cursor-attack.png", 256, 32);
const TALK: Art = Art::new("cursors/cursor-talk.png", 256, 32);
const DEFAULT: Art = Art::new("cursors/cursor-default.png", 23, 23);
const CROSSHAIR: Art = Art::new("cursors/cursor-crosshair.png", 23, 23);

/// The picture, the part of it and the width of the game cursor, all as drawn now.
fn shown(app: &mut App) -> TestResult<(Handle<Image>, Option<Rect>, Val)> {
    let world = app.world_mut();
    let (node, image) = world
        .query_filtered::<(&Node, &ImageNode), With<cursor::GameCursor>>()
        .single(world)?;
    assert_eq!(node.display, Display::Flex);
    Ok((image.image.clone(), image.rect, node.width))
}
fn known(app: &App, art: Art) -> Option<Handle<Image>> {
    app.world().resource::<LocalArt>().known(art).cloned()
}
/// The pointer rests on the creature of `fixture`.
fn with_folder(root: &std::path::Path) -> TestResult<App> {
    let mut app = fixture(0)?;
    app.insert_resource(LocalArt::at(root));
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    owner.settings.preferences.system_cursor = false;
    owner.settings.preferences.animated_cursor = false;
    owner.settings.preferences.large_cursor = false;
    app.update();
    Ok(app)
}

#[test]
fn the_cursor_shows_the_action_of_a_click_from_the_folder() -> TestResult {
    let folder = tempfile::tempdir()?;
    for art in [ATTACK, DEFAULT, CROSSHAIR] {
        write(folder.path(), art)?;
    }
    let mut app = with_folder(folder.path())?;
    let (image, rect, width) = shown(&mut app)?;
    assert_eq!(Some(image), known(&app, ATTACK));
    assert_eq!(rect, Some(Rect::new(0., 0., 32., 32.)));
    assert_eq!(width, px(32.));

    // The crosshair of the options and of "Use with" goes before the action.
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .cursor_crosshair = true;
    app.update();
    let (image, rect, width) = shown(&mut app)?;
    assert_eq!(Some(image), known(&app, CROSSHAIR));
    assert_eq!(rect, Some(Rect::new(0., 0., 23., 23.)));
    assert_eq!(width, px(23.));

    // Away from the map there is no action.
    app.world_mut()
        .query_filtered::<&mut Window, With<PrimaryWindow>>()
        .single_mut(app.world_mut())?
        .set_physical_cursor_position(Some(DVec2::new(2., 2.)));
    app.update();
    let (image, _, _) = shown(&mut app)?;
    assert_eq!(Some(image), known(&app, DEFAULT));
    Ok(())
}

#[test]
fn a_held_modifier_takes_the_action_cursor_away() -> TestResult {
    let folder = tempfile::tempdir()?;
    write(folder.path(), ATTACK)?;
    let mut app = with_folder(folder.path())?;
    assert_eq!(
        app.world().resource::<HintState>().action,
        Some(PointerAction::Attack)
    );
    let mut keys = ButtonInput::<KeyCode>::default();
    keys.press(KeyCode::ShiftLeft);
    app.insert_resource(keys);
    app.update();
    assert_eq!(app.world().resource::<HintState>().action, None);
    assert_eq!(shown(&mut app)?.1, None);
    Ok(())
}

#[test]
fn a_missing_or_wrong_cursor_keeps_the_drawn_one() -> TestResult {
    let folder = tempfile::tempdir()?;
    write(
        folder.path(),
        Art {
            width: 128,
            ..ATTACK
        },
    )?;
    let mut app = with_folder(folder.path())?;
    let (image, rect, width) = shown(&mut app)?;
    assert_eq!(known(&app, ATTACK), None);
    assert_eq!(rect, None);
    assert_eq!(width, px(16.));
    let images = app.world().resource::<Assets<Image>>();
    assert_eq!(images.get(&image).ok_or("cursor image")?.width(), 16);
    Ok(())
}

#[test]
fn only_a_near_npc_of_the_left_click_scheme_offers_a_talk() -> TestResult {
    let folder = tempfile::tempdir()?;
    write(folder.path(), TALK)?;
    let mut app = with_folder(folder.path())?;
    let owner = app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("play")?;
    let own = play.view.own();
    let npc = |x| oteryn_session::WorldSpatialEntity {
        motion: None,
        entity: oteryn_session::EntityRef {
            identity: [8; 16],
            generation: 1,
        },
        kind: oteryn_session::EntityKind::Npc,
        display_name: None,
        position: oteryn_session::ActorPosition {
            x,
            y: 100,
            floor: 0,
        },
        detail: oteryn_session::EntityDetail::Actor {
            direction: oteryn_session::StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    for (x, scheme, action) in [
        (102, MouseScheme::LeftSmart, Some(PointerAction::Talk)),
        (102, MouseScheme::Regular, None),
        (102, MouseScheme::Classic, None),
        (104, MouseScheme::LeftSmart, None),
    ] {
        let view = PlayView::new(own, 0, &[])?.with_entities(vec![npc(x)])?;
        let tile = oteryn_renderer::TileCoord::new(x, 100);
        assert_eq!(
            view.pointer_action(tile, &play.link, scheme),
            action,
            "{x} {scheme:?}"
        );
    }
    Ok(())
}
