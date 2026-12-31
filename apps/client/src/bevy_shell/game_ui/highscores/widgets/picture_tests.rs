
use super::*;
use crate::bevy_shell::local_art::tests::{TestResult, cells, window_app, write};

#[test]
fn page_buttons_show_the_arrow_of_their_state() -> TestResult {
    let skip = page_sign(Kind::Last).ok_or("no sign")?;
    let step = page_sign(Kind::Previous).ok_or("no sign")?;
    assert!(skip.mirrored && !step.mirrored);
    assert_eq!(page_sign(Kind::Own), None);
    let off = step.disabled.ok_or("no disabled picture")?;
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        if present {
            for art in [skip.picture, step.picture, off] {
                write(folder.path(), art)?;
            }
        }
        let (mut app, skins) = window_app(folder.path());
        let parent = app.world_mut().spawn(Node::default()).id();
        let action = Action {
            generation: 1,
            revision: 1,
            kind: Kind::Close,
        };
        let mut commands = app.world_mut().commands();
        let mut show = |kind, enabled| {
            button(
                &mut commands,
                &skins,
                parent,
                action,
                kind,
                "<",
                18.,
                enabled,
            )
        };
        let last = show(Kind::Last, true);
        let previous = show(Kind::Previous, false);
        app.world_mut().flush();
        app.update();
        app.update();
        let count = usize::from(present);
        assert_eq!(cells(&app, last, skip.picture).len(), count);
        assert_eq!(cells(&app, previous, off).len(), count);
        assert!(cells(&app, previous, step.picture).is_empty());
    }
    Ok(())
}
