//! The keys that attack the next and the previous creature of the battle list.
use super::{gestures::sent_at_once, *};
use crate::{
    combat_input::CombatCommand,
    play::{CustomAction, SpecialAction},
};
use oteryn_session::{EntityKind, EntityRef, WorldSpatialEntity};

fn creature(id: u8, x: i32, y: i32) -> WorldSpatialEntity {
    let mut creature = gestures::actor(EntityKind::Creature, x, y);
    creature.entity.identity = [id; 16];
    creature
}

/// Three creatures in view and no target yet.
fn three_in_range(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    let creatures = vec![
        creature(1, 101, 100),
        creature(2, 100, 102),
        creature(3, 97, 100),
    ];
    outbox.bevy_hud_fixture(&creatures, None);
    *view = view.clone().with_entities(creatures)?;
    Ok(())
}

/// The visible rows of the battle list, from the top.
fn battle_list(f: &Fixture) -> Result<Vec<EntityRef>, Box<dyn std::error::Error>> {
    let owner = f.app.world().non_send::<HostOwner>();
    let rows = owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .filtered_battle_rows(0);
    Ok(rows.iter().map(|row| row.entity).collect())
}

/// Presses the key once per expected row; the server confirms every attack.
fn attacks_rows(action: SpecialAction, expected: [usize; 4]) -> TestResult {
    let mut f = fixture_with(1., false, false, three_in_range)?;
    bind_hotkey(&mut f, CustomAction::Special { action })?;
    let rows = battle_list(&f)?;
    assert_eq!(rows.len(), 3);
    for (press, row) in expected.into_iter().enumerate() {
        press_hotkey(&mut f)?;
        assert_eq!(
            sent_at_once(&mut f),
            vec![PlayCommand::Battle(CombatCommand::Attack(rows[row]))],
            "press {}",
            press + 1
        );
        f.outbox.bevy_hud_attack_reply(rows[row]);
        assert_eq!(battle_list(&f)?, rows, "an attack does not sort the list");
    }
    Ok(())
}

/// OTClient `battle.lua:1989`: from the top row down, and from the last row to the first.
#[test]
fn the_next_target_key_goes_down_the_battle_list_and_wraps() -> TestResult {
    attacks_rows(SpecialAction::AttackNext, [0, 1, 2, 0])
}

/// The same function with `previous`: from the first row to the last, then up.
#[test]
fn the_previous_target_key_goes_up_the_battle_list_and_wraps() -> TestResult {
    attacks_rows(SpecialAction::AttackPrevious, [0, 2, 1, 0])
}
