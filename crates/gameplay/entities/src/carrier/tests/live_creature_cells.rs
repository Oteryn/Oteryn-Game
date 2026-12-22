/// The plate settlement asks about a few authored cells on every encounter turn. The answer must
/// be the one the World census gives: living creatures only, no players, no other cells.
#[test]
fn live_creature_cells_among_agrees_with_the_live_census() {
    let at = |x| MovementLocalPosition { x, y: 0, floor: 7 };
    let mut runtime = runtime(8);
    place_creature(&mut runtime, at(1));
    place_creature(&mut runtime, at(2));
    place_creature(&mut runtime, at(3));
    place_player(&mut runtime, 40, at(4));
    let dead = runtime
        .current_live_creature_census()
        .expect("live census")
        .into_iter()
        .find(|actor| {
            runtime
                .read_actor_position(*actor)
                .is_ok_and(|position| position.position() == at(2))
        })
        .expect("creature on the second cell");
    kill_creature(&mut runtime, dead);

    let census = runtime
        .current_live_creature_census()
        .expect("live census")
        .into_iter()
        .map(|actor| {
            runtime
                .read_actor_position(actor)
                .expect("live position")
                .position()
        })
        .collect::<Vec<_>>();
    let asked = [at(1), at(2), at(4), at(5)];
    let expected = asked
        .into_iter()
        .filter(|cell| census.contains(cell))
        .collect::<Vec<_>>();
    assert_eq!(expected, vec![at(1)]);
    assert_eq!(runtime.live_creature_cells_among(&asked), Ok(expected));
    assert_eq!(runtime.live_creature_cells_among(&[]), Ok(Vec::new()));
}
