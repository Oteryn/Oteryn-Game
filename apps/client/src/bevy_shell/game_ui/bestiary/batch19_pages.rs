//! The names and pictures of the creatures on every page of the Bestiary, over a real session.
use super::*;
use crate::bevy_shell::game_ui::{outfit_preview::Assets, portraits::Portrait};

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

/// The name and the look of the picture on the creature's card.
fn card(app: &mut App, race: u16) -> Option<(String, u32)> {
    let card = control(app, &Act::Creature(race))?;
    let world = app.world();
    let (mut name, mut look) = (None, None);
    let mut open = vec![card];
    while let Some(entity) = open.pop() {
        name = name.or_else(|| world.get::<Text>(entity).map(|text| text.0.clone()));
        look = look.or_else(|| world.get::<Portrait>(entity).map(|portrait| portrait.look));
        // The first child is on top of the stack: the name stands above the count.
        let children = world.get::<Children>(entity).into_iter().flatten();
        open.extend(children.copied().collect::<Vec<_>>().into_iter().rev());
    }
    Some((name?, look?))
}

/// The kills of every creature, so that none is unknown.
fn progress() -> Result<Vec<u8>, Error> {
    use wire::charm_progression as progression;
    let bestiary = PAGES
        .iter()
        .flat_map(|page| page.iter())
        .map(|creature| {
            Ok(wire::bestiary::BestiaryRaceProgress {
                race: NonZeroU32::new(creature.0.into()).ok_or("race")?,
                kill_count: 1,
                kill_thresholds: [10, 20, 30],
            })
        })
        .collect::<Result<_, Error>>()?;
    progression::encode_charm_progression_reply(&progression::CharmProgressionReply {
        totals: None,
        outcome: progression::CharmProgressionOutcome::Query,
        fee_gold: 0,
        bestiary,
        charms: Default::default(),
    })
    .map_err(|e| format!("{e:?}").into())
}

#[test]
fn every_bestiary_page_names_and_pictures_its_creatures() -> Result<(), Error> {
    let mut exchanges = bestiary_opening()?;
    exchanges[0].2 = progress()?;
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
        // The client reads every page on its own, then shows the creatures by category.
        ready(app, |app| {
            link(app).is_ok_and(|link| link.charm_progression_panel().catalogue.complete)
        })?;
        for category in ["Demon", "Dragon", "Humanoid", "Mammal"] {
            let open = Act::Category(category.into());
            ready(app, |app| enabled(app, &open))?;
            click(app, &open).map_err(|e| e.to_string())?;
            app.update();
            for &(race, name, class, look) in PAGES.iter().flat_map(|page| page.iter()) {
                let expected = (class == category).then(|| (name.to_owned(), look));
                assert_eq!(card(app, race), expected, "{name} in {category}");
                // The empty picture keeps 32 in every byte.
                let picture = art.draw_portrait(look, 0, None)?;
                let painted = picture.as_chunks::<4>().0;
                let painted = painted.iter().any(|pixel| pixel[3] != 32);
                assert!(painted, "{name} has an empty picture");
            }
            click(app, &Act::Back).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}
