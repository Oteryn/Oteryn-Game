
use super::*;
use crate::bevy_shell::local_art::tests::{TestResult, cells, window_app, write};

#[test]
fn arrows_and_empty_places_take_the_players_pictures_only_when_present() -> TestResult {
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        if present {
            for art in [
                RIGHT.picture,
                RIGHT_FILLED.picture,
                THREE.picture,
                DOWN.picture,
                QUESTION.art,
            ] {
                write(folder.path(), art)?;
            }
        }
        let (mut app, skins) = window_app(folder.path());
        parts::draw_pictures(&mut app);
        let mut spawn = || app.world_mut().spawn(Node::default()).id();
        let [still, running, button, below, empty] = std::array::from_fn(|_| spawn());
        let mut commands = app.world_mut().commands();
        pointer(&mut commands, still);
        arrow(&mut commands, running, true);
        arrow(&mut commands, running, false);
        draw_arrow(&mut commands, button, true, THREE);
        down(&mut commands, below);
        place(&mut commands, &skins, empty, None, 34., None);
        app.world_mut().flush();
        app.update();
        let count = |root, art| cells(&app, root, art).len();
        let one = usize::from(present);
        assert_eq!(count(still, RIGHT.picture), one);
        assert_eq!(count(still, RIGHT_FILLED.picture), 0);
        assert_eq!(count(running, RIGHT.picture), one);
        assert_eq!(count(running, RIGHT_FILLED.picture), one);
        assert_eq!(count(button, THREE.picture), one);
        assert_eq!(count(below, DOWN.picture), one);
        assert_eq!(count(empty, QUESTION.art), one);
        let mut shapes = app.world_mut().query_filtered::<&Node, With<BuiltIn>>();
        assert!(
            shapes
                .iter(app.world())
                .all(|node| (node.display == Display::None) == present)
        );
    }
    Ok(())
}
