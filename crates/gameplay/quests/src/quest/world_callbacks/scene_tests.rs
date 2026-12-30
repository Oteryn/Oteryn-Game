use super::*;

#[test]
fn serpentine_lever_loads_both_source_branches() -> Result<(), String> {
    let callback = load()?
        .into_iter()
        .find(|callback| callback.key == "oteryn:quest-callback/serpentine-tower-lever")
        .ok_or("Serpentine Tower lever")?;
    assert_eq!(callback.selector.action, Some(5633));
    assert_eq!(callback.lever, Some([2772, 2773]));
    assert!(callback.reversible);
    let scene = callback.effects.scene.as_ref().ok_or("lever scene")?;
    assert!(scene.relocate_items_close);
    let cells: Vec<_> = [32867, 32868]
        .into_iter()
        .flat_map(|y| [33148, 33149].map(move |x| Position { x, y, floor: -9 }))
        .collect();
    assert_eq!(
        scene
            .open
            .iter()
            .map(|edit| edit.position)
            .collect::<Vec<_>>(),
        cells
    );
    assert_eq!(
        scene
            .close
            .iter()
            .map(|edit| edit.position)
            .collect::<Vec<_>>(),
        cells
    );
    assert_eq!(
        scene
            .evacuate_close
            .iter()
            .map(|movement| movement.from)
            .collect::<Vec<_>>(),
        cells
    );
    assert!(
        scene
            .open
            .iter()
            .all(|edit| edit.remove == Some(2129) && edit.allow_missing)
    );
    assert!(
        scene
            .close
            .iter()
            .all(|edit| edit.create == Some(2129) && edit.passable == Some(false))
    );
    for movement in &scene.evacuate_close {
        let landing = Position {
            y: 32869,
            ..movement.from
        };
        assert_eq!(movement.players_to, landing);
        assert_eq!(movement.creatures_to, landing);
        assert!(movement.all);
    }
    Ok(())
}

#[test]
fn katana_scene_closes_with_source_doorway_evacuation() -> Result<(), String> {
    let callbacks = load()?;
    let callback = callbacks
        .iter()
        .find(|callback| callback.key == "oteryn:quest-callback/katana-hidden-lever")
        .ok_or("Katana lever")?;
    let scene = callback.effects.scene.as_ref().ok_or("Katana scene")?;
    assert!(scene.direct_close);
    let mut broken = scene.clone();
    broken.close[0].passable = Some(true);
    assert!(!super::scene::valid_scene(callback, &broken));
    let doorway = Position {
        x: 32177,
        y: 32148,
        floor: -11,
    };
    let landing = Position {
        x: 32178,
        ..doorway
    };
    assert_eq!(callback.lever, Some([2772, 2773]));
    assert!(callback.reversible);
    assert_eq!(scene.close.len(), 1);
    let close = &scene.close[0];
    assert_eq!(close.position, doorway);
    assert_eq!(
        (close.remove, close.create, close.passable),
        (Some(5108), Some(5107), Some(false))
    );
    assert!(scene.evacuate_open.is_empty());
    assert_eq!(scene.evacuate_close.len(), 1);
    let evacuation = &scene.evacuate_close[0];
    assert_eq!(
        (
            evacuation.from,
            evacuation.players_to,
            evacuation.creatures_to
        ),
        (doorway, landing, landing)
    );
    assert!(evacuation.all);
    assert!(scene.relocate_items_close);
    Ok(())
}

#[test]
fn source_scenes_refuse_ambiguous_unbounded_and_value_bearing_edits() -> Result<(), String> {
    let source = include_str!("../../../../../../content/quests/native-scene-callbacks.json");
    let valid: serde_json::Value = serde_json::from_str(source).map_err(|e| e.to_string())?;
    let callbacks = parse(source)?;
    let index = callbacks
        .iter()
        .position(|callback| callback.key == "oteryn:quest-callback/mintwallin-cyclops-scene")
        .ok_or("Mintwallin scene")?;
    let scene = callbacks[index].effects.scene.as_ref().ok_or("scene")?;
    assert_eq!(
        scene.open.iter().filter(|e| e.remove == Some(1271)).count(),
        9
    );
    assert_eq!(
        scene.open.iter().filter(|e| e.create == Some(1270)).count(),
        2
    );
    for case in 0..8 {
        let mut bad = valid.clone();
        match case {
            0 => {
                bad["callbacks"][index]["effects"]["scene"]["open"][1]["position"] =
                    bad["callbacks"][index]["effects"]["scene"]["open"][0]["position"].clone()
            }
            1 => {
                bad["callbacks"][index]["effects"]["item_reward"] =
                    serde_json::json!({"item":"oteryn:item.tibia.i3031","count":1,"contents":[]})
            }
            2 => {
                bad["callbacks"][index]["effects"]["scene"]["open"] = serde_json::json!([]);
                bad["callbacks"][index]["effects"]["scene"]["remove_self"] = false.into();
            }
            3 => bad["callbacks"][index]["reversible"] = true.into(),
            4 => {
                let prototype = bad["callbacks"][index]["effects"]["scene"]["open"][0].clone();
                bad["callbacks"][index]["effects"]["scene"]["open"] = (0..33)
                    .map(|x| {
                        let mut edit = prototype.clone();
                        edit["position"]["x"] = (32000 + x).into();
                        edit
                    })
                    .collect::<Vec<_>>()
                    .into();
            }
            5 => {
                bad["callbacks"][index]["effects"]["scene"]["open"][0]["passable"] =
                    serde_json::Value::Null
            }
            6 => {
                bad["callbacks"][index]["effects"]["scene"]["open"][0]["position"] =
                    bad["callbacks"][index]["selector"]["position"].clone()
            }
            _ => bad["callbacks"][index]["effects"]["scene"]["unexpected"] = true.into(),
        }
        assert!(
            parse(&bad.to_string()).is_err(),
            "invalid source scene {case}"
        );
    }
    // The new owner does not expand the older passage primitive's eight-effect bound.
    let mut legacy = valid;
    legacy["callbacks"][index]["effects"] = serde_json::json!({});
    legacy["callbacks"][index]["passages"] = (32593..=32601)
        .map(|x| {
            serde_json::json!({
                "position":{"x":x,"y":32104,"floor":-14},"appearance":1271,"replacement":null
            })
        })
        .collect::<Vec<_>>()
        .into();
    assert!(parse(&legacy.to_string()).is_err());
    Ok(())
}

#[test]
fn scene_relocations_reject_unedited_duplicate_and_changed_landings() -> Result<(), String> {
    let source = include_str!("../../../../../../content/quests/authored-world-callbacks.json");
    let valid: serde_json::Value =
        serde_json::from_str(source).map_err(|error| error.to_string())?;
    let callbacks = parse_with_provenance(source, true)?;
    let index = valid["callbacks"]
        .as_array()
        .ok_or("callbacks")?
        .iter()
        .position(|callback| callback["key"] == "oteryn:quest-callback/authored-life-ring-bridge")
        .ok_or("bridge")?;
    let scene = callbacks[index]
        .effects
        .scene
        .as_ref()
        .ok_or("bridge scene")?;
    assert_eq!(
        scene.relocations[0].occupants,
        SceneRelocationOccupants::Top
    );
    for case in 0..5 {
        let mut bad = valid.clone();
        let relocation = &mut bad["callbacks"][index]["effects"]["scene"]["relocations"][0];
        match case {
            0 => relocation["from"][1] = relocation["from"][0].clone(),
            1 => relocation["to"] = relocation["from"][0].clone(),
            2 => relocation["from"][0]["x"] = 1.into(),
            3 => relocation["to"]["floor"] = (-11).into(),
            _ => relocation["occupants"] = "nearest".into(),
        }
        assert!(
            parse_with_provenance(&bad.to_string(), true).is_err(),
            "invalid relocation {case}"
        );
    }
    Ok(())
}

#[test]
fn authored_scene_progress_and_evacuation_keep_other_effect_guards() -> Result<(), String> {
    let callbacks = load()?;
    let bridge = callbacks
        .iter()
        .find(|c| c.key == "oteryn:quest-callback/authored-torch-lever-32098")
        .ok_or("torch scene")?;
    assert!(!bridge.storage.is_empty());
    let scene = bridge.effects.scene.as_ref().ok_or("scene")?;
    assert!(scene.evacuate_open.is_empty());
    assert_eq!(scene.evacuate_close.len(), 3);
    let value = serde_json::to_value(bridge).map_err(|e| e.to_string())?;
    let document =
        |c: serde_json::Value| serde_json::json!({"schema":1,"callbacks":[c]}).to_string();
    assert!(parse_with_provenance(&document(value.clone()), true).is_ok());
    for case in 0..5 {
        let mut bad = value.clone();
        let scene = &mut bad["effects"]["scene"];
        match case {
            0 => scene["evacuate_close"][0]["players_to"]["floor"] = (-11).into(),
            1 => scene["evacuate_close"][0]["players_to"] = scene["close"][0]["position"].clone(),
            2 => scene["evacuate_close"][1] = scene["evacuate_close"][0].clone(),
            3 => scene["evacuate_close"][0]["all"] = false.into(),
            _ => {
                bad["effects"]["scene"] = serde_json::Value::Null;
                bad["effects"]["item_cycle"] = serde_json::json!({"position":{"x":32099,"y":32205,"floor":-8},"remove":352,"create":5770});
            }
        }
        assert!(
            parse_with_provenance(&document(bad), true).is_err(),
            "invalid bounded scene {case}"
        );
    }
    Ok(())
}

#[test]
fn beregar_fenced_scenes_load_with_material_debits_and_exact_native_selectors() -> Result<(), String>
{
    let callbacks = load()?;
    let find = |label: &str| {
        callbacks
            .iter()
            .find(|callback| {
                callback.quest == "oteryn:quest.the_hidden_city_of_beregar_quest"
                    && callback.key.ends_with(label)
            })
            .ok_or_else(|| format!("missing Beregar callback {label}"))
    };
    for label in ["bridge-foundation", "bridge-rails"] {
        let callback = find(label)?;
        assert_eq!(callback.trigger, Trigger::Use);
        assert!(callback.has_fenced_scene());
        assert!(
            callback
                .item_on_target
                .as_ref()
                .is_some_and(|tool| { tool.reusable && tool.selected_instance })
        );
        assert!(callback.effects.carried_inputs.len() >= 2);
        assert!(gated_binding(callback)?.is_some());
        let mut unfenced = callback.clone();
        unfenced.requires_world_admission = false;
        assert!(!effects::valid(&unfenced));
    }
    for key in ["/load", "/unload", "/ignite"] {
        let tool = find(key)?;
        assert!(tool.requires_world_admission && tool.requires_durable_commit());
        assert!(gated_binding(tool)?.is_some());
    }
    let mut pump = find("/pump")?.clone();
    let machine = pump
        .effects
        .scene
        .as_mut()
        .and_then(|s| s.machine.as_mut())
        .ok_or("pump")?;
    let stage = machine
        .targets
        .iter_mut()
        .find(|t| !t.actions.is_empty())
        .ok_or("engine")?;
    // No stage may have two successors, even on a repeated footstep.
    stage.actions.push(stage.actions[0]);
    assert!(!effects::valid(&pump));
    let collapse = find("bridge-crossing")?;
    let evacuation = &collapse
        .effects
        .scene
        .as_ref()
        .ok_or("collapse scene")?
        .evacuate_open;
    assert!(matches!(evacuation.as_slice(), [movement] if movement.all));
    assert!(collapse.teleport.is_some());

    let maze = find("/wagon-maze")?
        .remote_teleport
        .as_ref()
        .ok_or("maze routes")?;
    let last = maze.alternatives.last().ok_or("maze exit")?;
    assert!(
        maze.select_destination(|position, appearance| {
            (position, appearance) == (last.position, last.appearance)
        })
        .is_none()
    );
    assert_eq!(
        maze.select_destination(|position, appearance| {
            (position, appearance) == (last.position, last.appearance)
                || last
                    .all
                    .iter()
                    .any(|guard| (position, appearance) == (guard.position, guard.appearance))
        }),
        Some(last.destination)
    );
    assert_eq!(maze.select_destination(|_, _| true), Some(maze.destination));

    for label in [
        "/gap",
        "/tunnel",
        "/elevator-50092",
        "/elevator-50093",
        "/discover-ore-wagon",
    ] {
        let route = find(label)?;
        assert_eq!(route.trigger, Trigger::StepIn);
        assert!(route.selector.position.is_some() && route.selector.appearance.is_some());
    }
    Ok(())
}

#[test]
fn beregar_railway_preserves_preexisting_quest_saves() -> Result<(), String> {
    let quest = "oteryn:quest.the_hidden_city_of_beregar_quest";
    let loaded = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let active = catalogue
        .definition_hash(quest)
        .ok_or("Beregar definition")?;
    // The published definitions before the railway, with it, and before the mug wait fix.
    for pin in [
        b"13ef7e3cc56507083244f2bb908c697dedecf33824e781bc6ddf39bcfe94f74a",
        b"70e24d0a3e8e76818595565d0d70a6240fbe5d3e289702ae81bb2150768f1397",
        b"6ba94a7185882e44da42213cd0c4ada6630f9ca4060106776cedc0065cb63094",
    ] {
        let prior = super::super::published_quest_pins::hash(pin);
        assert_ne!(prior, active);
        assert!(super::super::npc_rules::legacy_defaults(catalogue, quest, &prior).is_some());
    }
    Ok(())
}

#[test]
fn outlaw_camp_power_scenes_require_distinct_cells_and_a_guarded_conversion() -> Result<(), String>
{
    let callbacks = load()?;
    let find = |name: &str| {
        callbacks
            .iter()
            .find(|callback| callback.key.ends_with(name))
            .ok_or_else(|| format!("missing Outlaw Camp {name}"))
    };
    let transfer = find("/outlaw-camp-power-switch")?;
    let mut scene = transfer
        .effects
        .scene
        .clone()
        .ok_or("missing transfer scene")?;
    let movement = scene.ground_move.as_mut().ok_or("missing ring movement")?;
    assert_ne!(movement.from.floor, movement.to.floor);
    let landing = movement.to;
    assert_eq!(
        transfer
            .effects
            .magic
            .as_ref()
            .and_then(|magic| magic.position),
        Some(movement.from)
    );
    movement.to = movement.from;
    assert!(!super::scene::valid_scene(transfer, &scene));

    // Crystal actions_power_switch.lua:9-14: the switch turns on every pull.
    let mut turning = transfer.clone();
    let [resting, thrown] = turning.lever.ok_or("missing lever")?;
    let scene = turning.effects.scene.as_mut().ok_or("missing scene")?;
    scene.idle_turn = false;
    assert_eq!(turning.idle_lever(thrown, false), None);
    let scene = turning.effects.scene.as_mut().ok_or("missing scene")?;
    scene.idle_turn = true;
    let mut scene = scene.clone();
    assert!(super::scene::valid_scene(&turning, &scene));
    assert_eq!(turning.idle_lever(resting, true), None);
    assert_eq!(turning.idle_lever(resting, false), Some(thrown));
    assert_eq!(turning.idle_lever(thrown, true), Some(resting));
    assert_eq!(turning.idle_lever(1, false), None);
    scene.ground_move = None;
    assert!(!super::scene::valid_scene(&turning, &scene));

    let burn = find("/outlaw-camp-power-burn")?;
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    assert!(loaded.catalogue().transition(&burn.key).is_some());
    let scene = burn.effects.scene.as_ref().ok_or("missing burn scene")?;
    assert!(scene.ground_conversion);
    assert!(scene.idle_turn);
    assert_eq!(burn.offerings[0].position, landing);
    assert!(
        scene
            .open
            .iter()
            .any(|edit| edit.position == landing && edit.create == Some(2118))
    );
    let mut unguarded = burn.clone();
    unguarded.world_requirements.clear();
    assert!(!super::scene::valid_scene(&unguarded, scene));
    Ok(())
}

#[test]
fn demon_helmet_scene_loads_all_access_callbacks() -> Result<(), String> {
    let callbacks = load()?;
    let callbacks: Vec<_> = callbacks
        .iter()
        .filter(|row| row.key.starts_with("oteryn:quest-callback/demon-helmet-"))
        .collect();
    assert_eq!(callbacks.len(), 3);
    let mut opening = callbacks
        .iter()
        .copied()
        .find(|row| row.trigger == Trigger::StepIn)
        .ok_or("wall opening")?
        .clone();
    let scene = opening.effects.scene.as_mut().ok_or("wall scene")?;
    assert_eq!(scene.player_pads.len(), 2);
    scene.player_pads[1] = scene.player_pads[0];
    assert!(validate_callbacks(&[opening]).is_err());

    let lever = callbacks
        .iter()
        .find(|row| row.trigger == Trigger::Use)
        .ok_or("lever")?;
    assert_eq!(lever.selector.unique, Some(30007));
    assert!(lever.selector.native.is_some());
    assert!(
        lever
            .effects
            .scene
            .as_ref()
            .ok_or("lever scene")?
            .open
            .iter()
            .any(|edit| edit.destination.is_some())
    );
    Ok(())
}
