//! The prey window with and without the player's own pictures.
use super::*;
use crate::bevy_shell::{
    game_ui::parts::probe::{cells, install},
    local_art::tests::write,
};

const DAMAGE: Art = Art::new("images/prey-bonus-damage-boost.png", 44, 92);
const REROLL: Art = Art::new("images/prey-list-reroll.png", 58, 45);
const REROLL_OFF: Art = Art::new("images/prey-list-reroll-disabled.png", 58, 45);
const ANY: Art = Art::new("images/prey-choose-prey.png", 64, 64);
const ANY_OFF: Art = Art::new("images/prey-choose-prey-disabled.png", 64, 64);
const ALL: [Art; 5] = [DAMAGE, REROLL, REROLL_OFF, ANY, ANY_OFF];

/// Slot 1 hunts with a damage bonus, slot 2 offers a creature, slot 3 is locked.
fn window(folder: &std::path::Path, cards: u8) -> Result<App, Box<dyn std::error::Error>> {
    let (mut app, _commands) = fixture_balance(cards)?;
    app.init_resource::<Assets<Image>>();
    install(&mut app, folder);
    app.update();
    Ok(app)
}

#[test]
fn slots_show_their_bonus_and_what_their_actions_can_do() -> TestResult {
    let folder = tempfile::tempdir()?;
    for art in ALL {
        write(folder.path(), art)?;
    }
    for (cards, shown, hidden) in [(5, ANY, ANY_OFF), (0, ANY_OFF, ANY)] {
        let mut app = window(folder.path(), cards)?;
        assert_eq!(cells(&mut app, DAMAGE).len(), 1);
        assert_eq!(cells(&mut app, REROLL).len(), 2);
        assert_eq!(cells(&mut app, shown).len(), 1);
        assert!(cells(&mut app, hidden).is_empty());
    }
    Ok(())
}

#[test]
fn without_the_folder_the_actions_keep_their_width() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut app = window(folder.path(), 5)?;
    for art in ALL {
        assert!(cells(&mut app, art).is_empty());
    }
    let choose = named(&mut app, "prey.wildcard.choose.2")?;
    let node = app.world().get::<Node>(choose).ok_or("choose")?;
    assert_eq!(node.width, px(204.));
    Ok(())
}

/// The shown fields under the pictured actions, by their texts.
fn fields(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let shown: Vec<Entity> = world
        .query_filtered::<(Entity, &Node), With<describe::Below>>()
        .iter(world)
        .filter(|(_, node)| node.display == Display::Flex)
        .map(|(entity, _)| entity)
        .collect();
    let mut texts: Vec<_> = world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .filter(|(_, parent)| shown.contains(&parent.parent()))
        .map(|(text, _)| text.0.clone())
        .collect();
    texts.sort();
    texts
}

#[test]
fn a_pictured_action_has_its_price_below_it() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut app = window(folder.path(), 5)?;
    assert!(fields(&mut app).is_empty());
    for art in ALL {
        write(folder.path(), art)?;
    }
    let mut app = window(folder.path(), 5)?;
    app.update();
    // Both lists can be drawn for free; any creature costs five cards.
    assert_eq!(fields(&mut app), ["5", "Free", "Free"]);
    Ok(())
}
