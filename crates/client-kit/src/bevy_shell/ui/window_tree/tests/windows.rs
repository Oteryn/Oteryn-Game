//! Each window of the file: its parts in their order, and a changed file that moves one.
use super::*;
use serde_json::Value;

/// The parts of a tree from top to bottom: `#` and the slot, `!` and the action, or the name.
fn outline(tree: &Item) -> Vec<String> {
    let mut world = World::new();
    let (root, slots) = {
        let mut commands = world.commands();
        let built = build(&mut commands, &skins(), tree);
        let actions = built.buttons.iter();
        let actions = actions.map(|(button, action)| (*button, format!("!{action}")));
        let slots = built.slots.iter();
        let slots = slots.map(|(name, slot)| (slot.entity, format!("#{name}")));
        let slots: BTreeMap<_, _> = actions.chain(slots).collect();
        (built.root, slots)
    };
    world.flush();
    let mut parts = Vec::new();
    let mut open = vec![root];
    while let Some(entity) = open.pop() {
        let name = || world.get::<Name>(entity).map(|name| name.to_string());
        parts.extend(slots.get(&entity).cloned().or_else(name));
        open.extend(children(&world, entity).into_iter().rev());
    }
    parts
}

/// Checks the parts of a window against `expected`, and that it follows a file in which the
/// first two parts of the list at `list` changed their places.
fn keeps_and_moves(plan: &Plan, expected: &str, list: &str) -> TestResult {
    let tree = compiled(plan)?;
    let parts = outline(&tree);
    assert_eq!(parts.join(" "), expected);
    let mut file: Value = serde_json::from_str(Section::Windows.compiled())?;
    file.get_mut(plan.id)
        .and_then(|window| window.pointer_mut(list))
        .and_then(Value::as_array_mut)
        .filter(|list| list.len() > 1)
        .ok_or("no such list")?
        .swap(0, 1);
    let mut live = Live::default();
    live.accept(read(&file.to_string())?);
    let (edit, moved) = plan.tree(Some(&live));
    assert_eq!(edit, 1);
    let mut moved = outline(moved);
    assert_ne!(moved, parts, "a part moved");
    let mut parts = parts;
    moved.sort();
    parts.sort();
    assert_eq!(moved, parts, "and none is lost");
    Ok(())
}

#[test]
fn the_skills_keep_their_rows_and_follow_the_file() -> TestResult {
    keeps_and_moves(
        &SKILLS,
        "skills.content #header #level skills.row skills.label #level.value #level.bar \
         skills.row skills.label #experience.value #xp_rate skills.row skills.label \
         #xp_rate.value #xp_boost skills.row skills.label #xp_boost.value #hit_points \
         skills.row skills.label #hit_points.value #mana skills.row skills.label \
         #mana.value #soul skills.row skills.label #soul.value #capacity skills.row \
         skills.label #capacity.value #speed skills.row skills.label #speed.value #food \
         skills.row skills.label #food.value #stamina skills.row skills.label \
         #stamina.value #stamina.bar #offline_training skills.row skills.label \
         #offline_training.value #offline_training.bar #skills",
        "/children/0/children",
    )
}
#[test]
fn a_trained_skill_keeps_its_line_and_its_bar() -> TestResult {
    keeps_and_moves(
        &SKILLS_ROW,
        "skills.slot skills.row #label #value #bar",
        "/children",
    )
}
#[test]
fn the_vip_list_stands_over_its_message() -> TestResult {
    keeps_and_moves(&VIP, "#list #groups #consent #message", "/children")
}
#[test]
fn a_contact_keeps_its_icon_its_name_and_its_menu() -> TestResult {
    keeps_and_moves(
        &VIP_ROW,
        "vip.entry #icon #icon_text #name #menu",
        "/children",
    )
}
#[test]
fn the_analytics_selector_keeps_its_buttons_and_their_order() -> TestResult {
    keeps_and_moves(
        &ANALYTICS_SELECTOR,
        "analytics.tools !session !loot !supply !impact !input !xp !loot-tracker !party \
         !bosses !overview !hunting !damage !healing !kills",
        "/children",
    )
}
