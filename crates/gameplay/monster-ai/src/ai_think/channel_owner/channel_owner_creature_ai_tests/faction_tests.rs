//! Crystal monster.cpp:222-227 and :975-1003 with the factions of its quara and rootthing
//! species: each names the other and the players as enemies.
use super::*;

type Faction = (&'static str, &'static [&'static str]);
const QUARA: Option<Faction> = Some(("FACTION_QUARA", &["FACTION_PLAYER", "FACTION_ROOTTHING"]));
const ROOTTHING: Option<Faction> =
    Some(("FACTION_ROOTTHING", &["FACTION_PLAYER", "FACTION_QUARA"]));
const LION: Option<Faction> = Some(("FACTION_LION", &["FACTION_LIONUSURPERS"]));
const USURPER: Option<Faction> =
    Some(("FACTION_LIONUSURPERS", &["FACTION_LION", "FACTION_PLAYER"]));

fn of_faction(
    channel: &mut Channel,
    position: MovementLocalPosition,
    faction: Option<Faction>,
) -> ExactActorRef {
    let creature = channel
        .runtime
        .admit_pinned_test_creature(position)
        .expect("creature");
    let mut behavior = rat(1);
    behavior.faction = faction.map(|(own, enemies)| {
        serde_json::from_value(serde_json::json!({
            "faction": own,
            "enemy_factions": enemies,
            "prefer_player": false,
            "prefer_master": false,
        }))
        .expect("faction")
    });
    channel
        .table
        .admit_creature(&channel.runtime, creature, Some(&behavior), &spells(), 0)
        .expect("admitted");
    creature
}

/// The two next to each other, the player further from both of them.
fn target_of(
    first: Option<Faction>,
    second: Option<Faction>,
) -> (Option<ExactActorRef>, ExactActorRef, ExactActorRef) {
    let mut channel = Channel::new();
    let hunter = of_faction(&mut channel, at(110, 100), first);
    let other = of_faction(&mut channel, at(109, 100), second);
    let batch = channel
        .table
        .reserve_current_thinks(&mut channel.runtime, 0)
        .expect("reserve");
    let players = [channel.player_candidate()];
    reserved_current_think_tests::finish_with_players(&mut channel, batch, &players)
        .expect("thinks");
    let target = channel.table.state(hunter).and_then(|state| state.target());
    (target, other, channel.player)
}

#[test]
fn hostile_factions_fight_and_all_others_leave_each_other_alone() {
    let (target, other, _) = target_of(QUARA, ROOTTHING);
    assert_eq!(target, Some(other));
    for (first, second) in [
        (QUARA, QUARA),
        (QUARA, None),
        (None, ROOTTHING),
        (None, None),
    ] {
        let (target, _, player) = target_of(first, second);
        assert_eq!(target, Some(player));
    }
}

#[test]
fn a_faction_that_leaves_players_alone_only_fights_its_enemies() {
    let (target, other, _) = target_of(LION, USURPER);
    assert_eq!(target, Some(other));
    assert_eq!(target_of(LION, None).0, None);
}

/// The spell a monster chose for a creature leaves the queue of the spells on players.
#[test]
fn a_spell_on_an_enemy_creature_is_set_aside() {
    let mut channel = Channel::new();
    let lion = of_faction(&mut channel, at(110, 100), LION);
    let usurper = of_faction(&mut channel, at(109, 100), USURPER);
    let mut asides = Vec::new();
    for second in 0..4 {
        let batch = channel
            .table
            .reserve_current_thinks(&mut channel.runtime, second * SECOND)
            .expect("reserve");
        let players = [channel.player_candidate()];
        let reports =
            reserved_current_think_tests::finish_with_players(&mut channel, batch, &players)
                .expect("thinks");
        // The lion leaves players alone, so none of its spells may look for one.
        assert!(
            reports
                .iter()
                .flat_map(|(_, report)| &report.proposals)
                .all(|cast| cast.issuer != lion)
        );
        asides.extend(channel.table.take_creature_casts());
    }
    assert!(
        asides
            .iter()
            .any(|cast| (cast.issuer, cast.target) == (lion, usurper))
    );
    assert!(channel.table.take_creature_casts().is_empty());
    assert!(channel.table.hurts(lion, usurper));
}
