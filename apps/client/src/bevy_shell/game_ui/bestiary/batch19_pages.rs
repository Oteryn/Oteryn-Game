//! The names and pictures of the creatures on every page of the Bestiary, over a real session.
use super::*;
use crate::bevy_shell::game_ui::{cyclopedia::artwork::Portrait, outfit::preview::Assets};

/// The number on the page, then the name, class and look type of the creature records under
/// `content/`.
type Creature = (u16, &'static str, &'static str, u32);
const PAGES: [&[Creature]; 3] = [
    &[(5, "Orc", "Humanoid", 5), (15, "Troll", "Humanoid", 15)],
    &[(16, "Bear", "Mammal", 16), (21, "Rat", "Mammal", 21)],
    &[(34, "Dragon", "Dragon", 34), (35, "Demon", "Demon", 35)],
];

fn page(index: usize) -> catalogue::Page {
    let last = PAGES[index].last().map(|creature| creature.0);
    catalogue::Page {
        next: last.filter(|_| index + 1 < PAGES.len()),
        categories: ["Demon", "Dragon", "Humanoid", "Mammal"]
            .map(String::from)
            .to_vec(),
        cards: PAGES[index]
            .iter()
            .map(|&(race, name, category, look)| catalogue::Card {
                race,
                name: name.into(),
                category: category.into(),
                outfit_look_type: look,
                ..Default::default()
            })
            .collect(),
    }
}

/// The title and the look of the picture on the creature's tile. The selected tile has a sign
/// before its title.
fn tile(app: &mut App, race: u16) -> Option<(String, u32)> {
    let world = app.world_mut();
    let tile = world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| (control.kind == Kind::Select(race)).then_some(entity))?;
    let parts: Vec<Entity> = world.get::<Children>(tile)?.iter().collect();
    let title = &parts.iter().find_map(|part| world.get::<Text>(*part))?.0;
    let title = title.strip_prefix("> ").unwrap_or(title).to_owned();
    let look = parts.iter().find_map(|part| world.get::<Portrait>(*part))?;
    Some((title, look.0))
}

#[test]
fn every_bestiary_page_names_and_pictures_its_creatures() -> Result<(), Error> {
    let mut exchanges = bestiary_opening()?;
    exchanges[1].2 = catalogue::encode_page(&page(0)).map_err(|e| format!("{e:?}"))?;
    for index in 1..PAGES.len() {
        // The next page starts after the last race of the page before it.
        let after = PAGES[index - 1].last().ok_or("a page without rows")?.0;
        let after = after.to_le_bytes();
        exchanges.push((
            84,
            vec![255, 1, after[0], after[1], 0, 0, 0, 1],
            catalogue::encode_page(&page(index)).map_err(|e| format!("{e:?}"))?,
        ));
    }
    scenario(&[67], exchanges, |app| {
        ready(app, |app| {
            link(app).is_ok_and(|link| link.charm_progression_panel().selected)
        })?;
        link(app)?.charm_progression_open();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut art = Assets::load(&root)?;
        for (index, creatures) in PAGES.iter().enumerate() {
            if index > 0 {
                ready(app, |app| enabled(app, Kind::Catalogue(1)).unwrap_or(false))?;
                click(app, Kind::Catalogue(1)).map_err(|e| e.to_string())?;
            }
            ready(app, |app| tile(app, creatures[0].0).is_some())?;
            for &(race, name, category, look) in *creatures {
                assert_eq!(
                    tile(app, race),
                    Some((format!("{name} [{category}]"), look)),
                    "page {}",
                    index + 1
                );
                // The empty picture keeps 32 in every byte.
                let picture = art.draw_portrait(look, 0, None)?;
                let painted = picture.as_chunks::<4>().0;
                let painted = painted.iter().any(|pixel| pixel[3] != 32);
                assert!(painted, "{name} has an empty picture");
            }
            let other = PAGES[(index + 1) % PAGES.len()][0].0;
            assert_eq!(tile(app, other), None, "a row of another page stays");
        }
        Ok(())
    })
}
