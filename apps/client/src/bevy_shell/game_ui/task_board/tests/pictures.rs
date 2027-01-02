//! The Task Board with and without the player's own pictures.
use super::*;
use crate::bevy_shell::{
    game_ui::{
        parts::probe,
        task_board::pictures::{BOUNTY, BOUNTY_POINTS, CHECK, KNOWN, RAISED},
    },
    local_art::{Art, tests::write},
};

const SILVER: Art = Art::new("images/taskboard/icon-bounty-task-silver.png", 33, 43);
const GOLD: Art = Art::new("images/taskboard/icon-bounty-task-gold.png", 33, 43);
const MOUNT: Art = Art::new(
    "images/taskboard/backdrop_huntingtaskpoint_shop_Mount.png",
    44,
    29,
);
const ALL: [Art; 8] = [
    BOUNTY.art,
    SILVER,
    GOLD,
    RAISED.art,
    KNOWN.art,
    BOUNTY_POINTS.art,
    CHECK.art,
    MOUNT,
];

/// Three bounties: a plain one with a finished Bestiary entry, a silver one and a gold one that
/// the bonus chance has raised; and one mount that the player owns.
fn board(folder: &std::path::Path) -> Result<ExtraFixture, Box<dyn std::error::Error>> {
    let mut shown = panel();
    shown.open = true;
    shown.markers.bounty_bestiary = 1;
    shown.markers.bounty_rarity_bonus = 1 << 2;
    for offer in shown.weekly.iter_mut().flat_map(|reply| &mut reply.shop) {
        offer.bought = true;
    }
    let (link, commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    outbox.bevy_task_board_fixture(shown);
    let app = task_board_app_with(link, |app| probe::install(app, folder))?;
    Ok((app, commands, outbox))
}

fn counts(app: &mut App) -> [usize; 8] {
    ALL.map(|art| probe::cells(app, art).len())
}

#[test]
fn bounties_and_rewards_show_the_pictures_of_their_state() -> Result<(), Box<dyn std::error::Error>>
{
    let folder = tempfile::tempdir()?;
    for art in ALL {
        write(folder.path(), art)?;
    }
    let (mut app, _commands, _outbox) = board(folder.path())?;
    // The points stand on the three bounties, over the talisman, beside the price of its four
    // paths and in the footer.
    assert_eq!(counts(&mut app), [3, 1, 1, 1, 1, 9, 0, 0]);
    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Shop)))?;
    assert_eq!(counts(&mut app), [0, 0, 0, 0, 0, 1, 1, 1]);
    Ok(())
}

#[test]
fn without_the_folder_the_board_keeps_its_words() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let (mut app, _commands, _outbox) = board(folder.path())?;
    assert_eq!(counts(&mut app), [0; 8]);
    let world = app.world_mut();
    let mut texts = world.query::<&Text>();
    for word in ["Silver", "Bestiary complete", "Bounty points: 5"] {
        assert!(texts.iter(world).any(|text| text.0 == word), "{word}");
    }
    Ok(())
}
