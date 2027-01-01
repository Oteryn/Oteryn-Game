use super::*;
use bevy::ui_widgets::Button;
mod windows;
type TestResult = Result<(), Box<dyn std::error::Error>>;

const PLAN: Plan = Plan {
    id: "test",
    actions: &["close"],
    slots: &["list"],
};

fn skins() -> Skins {
    Skins {
        buttons: source::ButtonImages {
            up: default(),
            down: default(),
        },
        checked: default(),
        unchecked: default(),
        frame: default(),
        inset: default(),
        font: default(),
    }
}

/// Builds a tree and returns the world with the root and the named slots.
fn built(tree: &Item, slots: &[&str]) -> (World, Entity, Vec<Slot>) {
    let mut world = World::new();
    let (root, slots) = {
        let mut commands = world.commands();
        let built = build(&mut commands, &skins(), tree);
        (
            built.root,
            slots.iter().map(|name| built.slot(name)).collect(),
        )
    };
    world.flush();
    (world, root, slots)
}

fn children(world: &World, entity: Entity) -> Vec<Entity> {
    world
        .get::<Children>(entity)
        .map(|children| children.iter().collect())
        .unwrap_or_default()
}

fn compiled(plan: &Plan) -> Result<Item, Box<dyn std::error::Error>> {
    Ok(read(Section::Windows.compiled())?
        .remove(plan.id)
        .ok_or("a window is missing in the file")?)
}

#[test]
fn the_checked_in_file_is_valid() {
    assert_eq!(read(Section::Windows.compiled()).err(), None);
    assert_eq!(COMPILED.len(), plans::ALL.len(), "no window is missing");
}

#[test]
fn a_window_that_the_file_leaves_out_is_the_compiled_one() -> TestResult {
    let mut file: BTreeMap<String, serde_json::Value> =
        serde_json::from_str(Section::Windows.compiled())?;
    file.remove(SATELLITE_MAP.id);
    let trees = read(&serde_json::to_string(&file)?)?;
    assert_eq!(trees.get(SATELLITE_MAP.id), COMPILED.get(SATELLITE_MAP.id));
    assert_eq!(read("{}")?.len(), plans::ALL.len());
    Ok(())
}

#[test]
fn nodes_of_the_code_take_the_place_that_the_file_gives_them() -> TestResult {
    let tree: Item = serde_json::from_str(
        r#"{"children": [{"slot": "a"}, {"kind": "place", "slot": "b"}, {"slot": "c"}]}"#,
    )?;
    let mut world = World::new();
    let parent = world.spawn_empty().id();
    // One of the nodes stands under the same parent already.
    let nodes = [world.spawn(ChildOf(parent)).id(), world.spawn_empty().id()];
    let (first, last) = {
        let mut commands = world.commands();
        let built = fill(&mut commands, &skins(), &tree, parent);
        built.put(&mut commands, "b", &nodes);
        (built.slot("a").entity, built.slot("c").entity)
    };
    world.flush();
    assert_eq!(children(&world, parent), [first, nodes[0], nodes[1], last]);
    Ok(())
}

#[test]
fn a_tree_with_a_mistake_is_refused() -> TestResult {
    let check = |parts: &str| -> Result<(), String> {
        let raw = format!(r#"{{"children": [{parts}]}}"#);
        let tree = serde_json::from_str(&raw).map_err(|error| error.to_string())?;
        PLAN.check(&tree)
    };
    let list = r#"{"kind": "scroll", "slot": "list"}"#;
    let close = r#"{"kind": "button", "action": "close", "text": "Close"}"#;
    check(&format!("{list}, {close}"))?;
    for (mistake, parts) in [
        ("a needed slot is missing", close.to_owned()),
        ("a needed action is missing", list.to_owned()),
        ("a slot stands twice", format!("{list}, {list}, {close}")),
        (
            "an unknown slot",
            format!(r#"{list}, {close}, {{"slot": "other"}}"#),
        ),
        (
            "an unknown action",
            format!(r#"{list}, {close}, {{"kind": "button", "action": "buy", "text": "Close"}}"#),
        ),
        (
            "an unknown text",
            format!(r#"{list}, {close}, {{"kind": "label", "text": "Qwertyuiop"}}"#),
        ),
        (
            "an unknown picture",
            format!(
                r#"{list}, {close}, {{"kind": "picture", "art": "none", "width": 9, "height": 9}}"#
            ),
        ),
        (
            "an unknown field",
            format!(r#"{list}, {close}, {{"colour": 1}}"#),
        ),
        (
            "a size that is no size",
            format!(r#"{list}, {close}, {{"width": "wide"}}"#),
        ),
        (
            "a place with a size",
            format!(r#"{close}, {{"kind": "place", "slot": "list", "width": 9}}"#),
        ),
        (
            "small letters on a box",
            format!(r#"{list}, {close}, {{"small": true}}"#),
        ),
        (
            "an action on a box",
            format!(r#"{list}, {close}, {{"action": "close"}}"#),
        ),
    ] {
        assert!(check(&parts).is_err(), "{mistake}");
    }
    Ok(())
}

#[test]
fn an_edit_changes_one_window_and_a_mistake_changes_none() -> TestResult {
    let mut live = Live::default();
    live.accept(read(Section::Windows.compiled())?);
    assert_eq!(SATELLITE_MAP.tree(Some(&live)).0, 0, "nothing was edited");
    let file = Section::Windows.compiled();
    let edited = file.replace(r#""width": 150"#, r#""width": 170"#);
    assert_ne!(edited, file);
    live.accept(read(&edited)?);
    let (edit, tree) = MANAGE_SHORTCUTS.tree(Some(&live));
    assert_eq!(edit, 1);
    assert_ne!(tree, MANAGE_SHORTCUTS.tree(None).1);
    assert_eq!(SATELLITE_MAP.tree(Some(&live)).0, 0);
    // The live file never delivers a content that `read` refuses, so the edit above stays.
    assert!(read(&edited.replace(r#""action": "close""#, r#""action": "buy""#)).is_err());
    live.accept(read(Section::Windows.compiled())?);
    assert_eq!(MANAGE_SHORTCUTS.tree(Some(&live)).0, 2, "taken back");
    Ok(())
}

#[test]
fn the_side_panel_keeps_its_parts_and_their_order() -> TestResult {
    let tree = compiled(&SIDE_PANEL)?;
    let (world, root, slots) = built(&tree, &["minimap", "vitals", "equipment", "toolbar"]);
    let name = |entity| world.get::<Name>(entity).map(Name::as_str);
    assert_eq!(name(root), Some("sidebar.panel"));
    let parts: Vec<_> = slots.iter().map(|slot| slot.entity).collect();
    assert_eq!(children(&world, root), parts);
    for (index, slot) in slots.iter().enumerate() {
        assert_eq!((slot.parent, slot.index), (root, index));
        let node = world.get::<Node>(slot.entity).ok_or("a part has no node")?;
        assert_eq!(
            (node.width, node.flex_shrink, node.flex_direction),
            (percent(100.), 0., FlexDirection::Column)
        );
    }
    assert_eq!(name(parts[3]), Some("sidebar.toolbar"));
    Ok(())
}

#[test]
fn the_manager_has_two_lists_with_their_arrows_and_two_buttons() -> TestResult {
    let tree = compiled(&MANAGE_SHORTCUTS)?;
    let (world, root, slots) = built(&tree, &["available", "displayed"]);
    let [lists, buttons] = children(&world, root)[..] else {
        return Err("the window has other parts".into());
    };
    let columns = children(&world, lists);
    assert_eq!(columns.len(), 4);
    for (slot, column) in slots.iter().zip([columns[0], columns[2]]) {
        let frame = children(&world, column)[1];
        assert_eq!((slot.parent, slot.index), (frame, 0));
        assert!(world.get::<ScrollArea>(slot.entity).is_some());
        let node = world.get::<Node>(frame).ok_or("a list has no node")?;
        assert_eq!(node.height, px(330.), "both lists are equally high");
    }
    for (place, width) in [(columns[1], 34.), (columns[3], 58.)] {
        let arrows = children(&world, place);
        assert_eq!(arrows.len(), 2);
        for arrow in arrows {
            assert!(world.get::<Button>(arrow).is_some());
            assert_eq!(
                world.get::<Node>(arrow).map(|node| node.width),
                Some(px(width))
            );
        }
    }
    assert_eq!(children(&world, buttons).len(), 2);
    Ok(())
}

#[test]
fn the_satellite_map_keeps_its_place_and_its_parts() -> TestResult {
    let tree = compiled(&SATELLITE_MAP)?;
    let (world, root, slots) = built(&tree, &["title", "map"]);
    let parts = children(&world, root);
    assert_eq!(parts.len(), 3);
    assert_eq!([parts[0], parts[2]], [slots[0].entity, slots[1].entity]);
    assert_eq!(children(&world, parts[1]).len(), 5);
    let node = world.get::<Node>(root).ok_or("the window has no node")?;
    assert_eq!(node.position_type, PositionType::Absolute);
    assert_eq!(
        (node.left, node.top, node.width),
        (px(180.), px(80.), px(500.))
    );
    Ok(())
}
