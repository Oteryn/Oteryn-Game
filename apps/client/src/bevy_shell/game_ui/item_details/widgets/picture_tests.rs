
use super::*;
use crate::bevy_shell::local_art::tests::{TestResult, window_app, write};

#[test]
fn the_copy_button_is_the_players_picture_or_keeps_its_name() -> TestResult {
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        if present {
            for art in COPY.0 {
                write(folder.path(), art)?;
            }
        }
        let (mut app, skins) = window_app(folder.path());
        let row = app.world_mut().spawn(Node::default()).id();
        let control = Control {
            key: Key {
                generation: 1,
                revision: 1,
            },
            kind: Kind::Copy,
        };
        button(
            &mut app.world_mut().commands(),
            &skins,
            row,
            control,
            "Copy",
            true,
            60.,
        );
        app.world_mut().flush();
        app.update();
        let world = app.world();
        let copy = world.get::<Children>(row).and_then(|row| row.first());
        let copy = *copy.ok_or("no button")?;
        let caption = world.get::<Children>(copy).and_then(|row| row.first());
        let caption = *caption.ok_or("no caption")?;
        let node = |entity| world.get::<Node>(entity).ok_or("no node");
        let side = if present { 20. } else { 60. };
        assert_eq!(node(copy)?.width, px(side));
        assert_eq!(node(caption)?.display == Display::None, present);
    }
    Ok(())
}
