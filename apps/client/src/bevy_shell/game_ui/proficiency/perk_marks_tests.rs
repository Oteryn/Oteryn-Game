//! What stands on the pictures of the perks: the spell, what of it is augmented, and the rank of
//! a shaped perk.
use super::*;
use crate::bevy_shell::game_ui::{parts::HoverText, projection::ItemWorth, spell_art};

fn named(app: &mut App, name: &str) -> Vec<Entity> {
    app.world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .filter_map(|(entity, shown)| (shown.as_str() == name).then_some(entity))
        .collect()
}

#[test]
fn a_perk_of_a_spell_shows_the_picture_of_the_spell() -> Result {
    let (link, mut commands, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_proficiency_initialize();
    open(&link)?;
    assert_eq!(command(&outbox, &mut commands)?.kind, 660);
    let mut page = catalogue(150);
    page.entries[0].levels[0].perks = vec![
        "spell augment (augment: life leech, spell client id: 80, value: 1/50)".into(),
        // The sheet has no picture of this spell.
        "spell augment (augment: cooldown, spell client id: 261, value: -2)".into(),
    ];
    publish(&outbox, &page)?;
    let mut app = shell(link)?;
    app.update();
    app.update();
    let spells = named(&mut app, "proficiency.perk.spell");
    let [berserk] = spells[..] else {
        return Err("one picture of a spell".into());
    };
    let drawn = app
        .world()
        .get::<ImageNode>(berserk)
        .ok_or("the picture")?
        .clone();
    let wanted = spell_art::image(app.world().resource::<AssetServer>(), 20);
    assert_eq!((drawn.image, drawn.rect), (wanted.image, wanted.rect));
    assert_eq!(named(&mut app, "proficiency.perk.corner").len(), 2);
    let corner = |text: &str| wording::perk(text).corner.map(|picture| picture.cell);
    assert_eq!(
        corner("spell augment (augment: life leech, spell client id: 80, value: 1/50)"),
        Some(Some([320, 0, 32, 32]))
    );
    assert_eq!(
        corner("spell augment (augment: cooldown, spell client id: 80, value: -2)"),
        Some(None)
    );
    assert_eq!(corner("life leech (value: 1/50)"), None);
    Ok(())
}

#[test]
fn a_shaped_perk_shows_its_effect_and_rank_in_the_tree() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_proficiency_state_initialize();
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    assert_eq!(command(&outbox, &mut commands)?.kind, 732);
    reply(&outbox, 2, first_slot(9, Some(false))?);
    app.update();
    // The saved perk was "Critical hit +1%"; its slot made this of it.
    assert!(says(&mut app, "Attack +1"));
    assert!(!says(&mut app, "Critical hit +1%"));
    assert_eq!(named(&mut app, "proficiency.perk.rank").len(), 1);
    let perk = control(&mut app, |kind| kind == Kind::Perk(0, 0)).ok_or("the perk")?;
    let hint = app.world().get::<HoverText>(perk).ok_or("its hover text")?;
    assert_eq!(hint.0, "Attack +1\nRank 1 of 10");
    Ok(())
}

#[test]
fn a_weapon_in_the_grid_has_the_frame_of_its_loot_value() -> Result {
    let (mut app, _commands, _outbox) = app()?;
    let world = app.world_mut();
    let areas: Vec<Entity> = world
        .query_filtered::<(Entity, &ChildOf), With<bevy::ui_widgets::ScrollArea>>()
        .iter(world)
        .filter(|(_, above)| world.get::<parts::List>(above.parent()).is_some())
        .map(|(area, _)| area)
        .collect();
    for area in areas {
        world.entity_mut(area).insert(ComputedNode {
            size: Vec2::new(300., 200.),
            inverse_scale_factor: 1.,
            ..default()
        });
    }
    for _ in 0..8 {
        app.update();
    }
    let mut worth: Vec<u32> = app
        .world_mut()
        .query::<&ItemWorth>()
        .iter(app.world())
        .map(|worth| worth.0)
        .collect();
    worth.sort_unstable();
    assert_eq!(worth, [258, 259]);
    Ok(())
}
