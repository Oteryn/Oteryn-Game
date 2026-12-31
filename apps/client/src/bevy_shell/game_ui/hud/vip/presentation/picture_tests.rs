
use super::*;
use crate::bevy_shell::local_art::tests::{TestResult, write};

#[test]
fn the_first_icons_come_from_the_players_strip_only_when_present() -> TestResult {
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        if present {
            write(folder.path(), OWN)?;
        }
        let mut app = App::new();
        app.insert_resource(Assets::<Image>::default())
            .insert_resource(LocalArt::at(folder.path()))
            .init_resource::<Preferences>()
            .add_systems(Startup, setup);
        app.update();
        let preferences = app.world().resource::<Preferences>();
        let own = app.world().resource::<LocalArt>().known(OWN);
        assert_eq!(own.is_some(), present);
        let first = own.unwrap_or(&preferences.atlas);
        assert_eq!(preferences.strip(Some(1)), first);
        assert_eq!(preferences.strip(Some(10)), first);
        // Our further icons and a contact without one keep the built-in strip.
        for icon in [Some(11), None] {
            assert_eq!(preferences.strip(icon), &preferences.atlas);
        }
    }
    Ok(())
}
