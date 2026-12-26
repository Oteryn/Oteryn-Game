use super::*;

#[test]
fn ancient_tomb_ground_add_companion_wall_uses_existing_scene_evacuation()
-> Result<(), Box<dyn std::error::Error>> {
    let callbacks = super::super::load()?;
    let walls: Vec<_> = callbacks
        .iter()
        .filter(|callback| callback.key.contains("/ancient-tombs-morguthis-wall-"))
        .collect();
    assert_eq!(walls.len(), 2);
    assert_ne!(walls[0].selector.native, walls[1].selector.native);
    assert_eq!(walls[0].effects.scene, walls[1].effects.scene);
    for wall in walls {
        let scene = wall.effects.scene.as_ref().ok_or("Morguthis wall scene")?;
        assert!(wall.reversible);
        assert!(wall.selector.native.is_some());
        assert!(scene.toggle_by_presence);
        assert!(scene.relocate_items_close);
        assert_eq!(scene.open[0].remove, scene.close[0].create);
        assert_eq!(scene.close[0].position, scene.evacuate_close[0].from);
        assert!(scene.evacuate_close[0].all);
    }
    Ok(())
}

#[test]
fn ancient_tomb_ground_add_rules_use_distinct_retained_anchors_and_real_tracks()
-> Result<(), Box<dyn std::error::Error>> {
    let catalogue = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let rules = rules()?;
    assert_eq!(rules.len(), 8);
    for rule in rules {
        assert_eq!(at(rule.anchor).map(|matched| &matched.key), Some(&rule.key));
        let recipient = rule.recipient.ok_or("recipient tile")?;
        assert_eq!(rule.recipients().collect::<Vec<_>>(), [recipient]);
        assert_eq!(rule.anchor.floor, recipient.floor);
        assert_eq!(
            rule.anchor.x.abs_diff(recipient.x) + rule.anchor.y.abs_diff(recipient.y),
            1
        );
        assert!(rule.destination.is_some_and(|to| to != recipient));
        assert!(moves_from(recipient));
        assert!(rule.key.starts_with(TRANSITION_PREFIX));
        for progress in &rule.progress {
            let track = catalogue
                .catalogue()
                .track(&progress.track)
                .ok_or("missing basin track")?;
            assert_eq!(track.quest, rule.quest);
            assert_eq!(progress.successor(track.initial), progress.value);
            if let Some(maximum) = progress.at_most {
                assert_eq!(progress.successor(maximum + 2), maximum + 2);
            }
        }
    }
    Ok(())
}

fn pillar() -> serde_json::Value {
    // Crystal movements_sacrifice_foods.lua:126-131, 164-206.
    serde_json::json!({
        "key": "oteryn:quest-transition/ground-add/darashia-pillar-1",
        "quest": "oteryn:quest.the_secret_library_quest",
        "anchor": {"x": 32963, "y": 32280, "floor": -10}, "ordinal": 1, "appearance": 15487,
        "item": "oteryn:item.tibia.i3606", "items": ["oteryn:item.tibia.i3250"],
        "areas": [
            {"from": {"x": 32964, "y": 32278, "floor": -10},
             "to": {"x": 32966, "y": 32290, "floor": -10}},
            {"from": {"x": 32961, "y": 32288, "floor": -10},
             "to": {"x": 32963, "y": 32290, "floor": -10}}
        ],
        "progress": [
            {"track": "eaten", "value": 1, "at_most": 3, "add": true},
            {"track": "line", "value": 6, "at_most": 5,
             "when": {"track": "eaten", "at_least": 4}}
        ],
        "offering": {"sign": {"x": 32961, "y": 32280, "floor": -10}, "ready": 27987,
            "taken": 27989, "placed": 24490, "for_ms": 300000},
        "notice": {"text": "You have completed the food offering ritual!",
            "when": {"track": "eaten", "at_least": 4}},
        "burn_effect": 0, "mismatch_effect": 0, "arrival_effect": 0,
        "sources": ["fixture"]
    })
}

fn read(value: serde_json::Value) -> Result<GroundAdd, String> {
    let rule: GroundAdd = serde_json::from_value(value).map_err(|error| error.to_string())?;
    rule.check().map(|()| rule)
}

#[test]
fn the_fourth_offering_ends_the_ritual_and_lowers_nothing() -> Result<(), String> {
    let rule = read(pillar())?;
    assert_eq!(rule.tracks(), BTreeSet::from(["eaten", "line"]));
    let mut values = BTreeMap::from([("eaten", 0), ("line", 2)]);
    for (due, after) in [
        (false, [1, 2]),
        (false, [2, 2]),
        (false, [3, 2]),
        (true, [4, 6]),
    ] {
        assert_eq!(rule.apply(&mut values), due);
        assert_eq!([values["eaten"], values["line"]], after);
    }
    values.insert("line", 7);
    assert!(rule.apply(&mut values), "the line shows again");
    assert_eq!([values["eaten"], values["line"]], [4, 7]);
    Ok(())
}

#[test]
fn the_first_area_is_searched_by_column_and_then_the_second() -> Result<(), String> {
    let rule = read(pillar())?;
    let cells: Vec<_> = rule.recipients().map(|cell| (cell.x, cell.y)).collect();
    assert_eq!(cells.len(), 39 + 9);
    assert_eq!(cells[..2], [(32964, 32278), (32964, 32279)]);
    assert_eq!(cells[13], (32965, 32278));
    assert_eq!(cells[39], (32961, 32288));
    assert_eq!(
        rule.accepted(),
        ["oteryn:item.tibia.i3606", "oteryn:item.tibia.i3250"]
    );
    Ok(())
}

#[test]
fn a_wrong_offering_is_refused() {
    for (field, value) in [
        ("key", serde_json::json!("oteryn:quest-transition/x")),
        ("items", serde_json::json!(["oteryn:item.tibia.i3606"])),
        ("areas", serde_json::json!([])),
        (
            "destination",
            serde_json::json!({"x": 1, "y": 1, "floor": -7}),
        ),
        (
            "progress",
            serde_json::json!([{"track": "eaten", "value": 1, "add": true}]),
        ),
        ("offering", serde_json::json!(null)),
        ("sources", serde_json::json!([])),
    ] {
        let mut wrong = pillar();
        wrong[field] = value;
        assert!(read(wrong).is_err(), "{field}");
    }
}

#[test]
fn the_three_pillars_take_three_different_foods_and_open_the_desert_door() -> Result<(), String> {
    let pillars: Vec<_> = all()
        .filter(|rule| rule.key.contains("/darashia-pillar-"))
        .collect();
    assert_eq!(pillars.len(), 3);
    let keys: Vec<_> = pillars.iter().map(|rule| rule.key.as_str()).collect();
    let eaten = "oteryn:quest-progress/quest/u11_80/the_secret_library/darashia/eaten_food";
    let callbacks = super::super::load().map_err(|error| error.to_string())?;
    let gate = callbacks
        .iter()
        .find(|callback| callback.key.ends_with("/secret-library/desert-door-5"))
        .and_then(|door| door.storage.iter().find(|gate| gate.track == eaten))
        .ok_or("desert door gate")?;
    let mut values: BTreeMap<_, _> = pillars[0]
        .tracks()
        .into_iter()
        .map(|key| (key, 0))
        .collect();
    for (offered, due) in [(1, false), (2, false), (3, true), (3, true)] {
        for rule in &pillars {
            assert_eq!(distinct_keys(rule), keys);
        }
        assert_eq!(pillars[0].apply(&mut values), due);
        assert_eq!(values[eaten], offered);
    }
    assert!((gate.minimum..=gate.maximum).contains(&values[eaten]));
    let basin = rules().map_err(|error| error.to_string())?;
    assert!(basin.iter().all(|rule| distinct_keys(rule).is_empty()));
    Ok(())
}
