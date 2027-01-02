//! The outfits of the appearance gallery in the colours the character wears.
use super::{cyclopedia::artwork::Portrait, *};
use oteryn_client_runtime::{
    appearance::{Catalogue, Context, OutfitOption, Selected, Selection},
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
                addons: 1,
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
            outfits: vec![OutfitOption {
                key: "knight".into(),
                look_type: 131,
                permitted_addons: 3,
            }],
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
    let worn = [PALETTE[3], PALETTE[1], PALETTE[0], PALETTE[2]];
    let portrait = |look, dye, addons, walking| Portrait {
        look,
        dye,
        addons,
        walking,
    };
    // The character stands in the header; its outfits walk with every addon it may wear.
    let own = portrait(131, Some(worn), 1, false);
    let knight = portrait(131, Some(worn), 3, true);
    assert_eq!(shown(&mut app), [own, knight]);

    click(&mut app, Kind::Tab(Tab::Mounts))?;
    command(&outbox, &mut commands)?;
    response(&outbox, page.encode().map_err(|_| "gallery page")?);
    app.update();
    assert_eq!(shown(&mut app), [own, portrait(392, None, 0, true)]);
    Ok(())
}

/// The portraits of the window, the standing one first.
fn shown(app: &mut App) -> Vec<Portrait> {
    let mut shown: Vec<_> = app
        .world_mut()
        .query::<&Portrait>()
        .iter(app.world())
        .copied()
        .collect();
    shown.sort_by_key(|portrait| portrait.walking);
    shown
}
