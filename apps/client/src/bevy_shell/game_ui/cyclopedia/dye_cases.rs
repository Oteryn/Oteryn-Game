//! The outfits of the appearance gallery in the colours the character wears.
use super::*;
use oteryn_client_runtime::{
    appearance::{Catalogue, Context, Selected, Selection},
    cyclopedia_character::gallery,
};

const PALETTE: [[u8; 3]; 4] = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [9, 9, 9]];

#[test]
fn the_gallery_shows_outfits_in_the_colours_the_character_wears() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    outbox.bevy_outfit_test_panel(oteryn_client_ui::appearance::Panel {
        selected: true,
        confirmed: Some(Selected {
            selection: Selection {
                outfit_key: "knight".into(),
                colours: [3, 1, 0, 2],
                addons: 0,
                mount_key: None,
            },
            revision: 1,
            provenance: String::new(),
        }),
        catalogue: Some(Catalogue {
            context: Context {
                content_generation: [1; 32],
                cosmetics_digest: [2; 32],
            },
            root_revision: 1,
            selected: None,
            palette: PALETTE.into(),
            outfits: vec![],
            mounts: vec![],
        }),
        ..Default::default()
    });
    app.update();
    let looks = Kind::Tab(Tab::Character(CharacterTab::Appearances));
    click(&mut app, looks)?;
    command(&outbox, &mut commands)?;
    let entry = |kind, key: &str, look_type| gallery::Entry {
        kind,
        key: key.into(),
        look_type,
    };
    let page = gallery::Page {
        offset: 0,
        total: 2,
        entries: vec![
            entry(gallery::Kind::Outfit, "knight", 131),
            entry(gallery::Kind::Mount, "oteryn:mount/war_horse", 392),
        ],
    };
    response(&outbox, page.encode().map_err(|_| "gallery page")?);
    app.update();
    let mut shown: Vec<_> = app
        .world_mut()
        .query::<&super::cyclopedia::artwork::Portrait>()
        .iter(app.world())
        .map(|portrait| (portrait.0, portrait.1))
        .collect();
    shown.sort_unstable();
    let worn = [PALETTE[3], PALETTE[1], PALETTE[0], PALETTE[2]];
    assert_eq!(shown, [(131, Some(worn)), (392, None)]);
    Ok(())
}
