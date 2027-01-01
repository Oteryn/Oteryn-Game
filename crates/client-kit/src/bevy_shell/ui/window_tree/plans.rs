//! The windows of the section `windows` and what the code of each offers to its tree.
use super::Plan;

/// Every window of the file, in the order of their names.
pub(super) static ALL: &[&Plan] = &[
    &MANAGE_SHORTCUTS,
    &SATELLITE_MAP,
    &SIDE_PANEL,
    &SKILLS,
    &SKILLS_ROW,
];

pub static MANAGE_SHORTCUTS: Plan = Plan {
    id: "manage_shortcuts",
    actions: &["show", "hide", "up", "down", "reset", "close"],
    slots: &["available", "displayed"],
};
pub static SATELLITE_MAP: Plan = Plan {
    id: "satellite_map",
    actions: &["close", "zoom_in", "zoom_out", "floor_up", "floor_down"],
    slots: &["title", "map"],
};
/// The upper part of the right side bar. It is built once, so an edit shows after a restart.
pub static SIDE_PANEL: Plan = Plan {
    id: "side_panel",
    actions: &[],
    slots: &["minimap", "vitals", "equipment", "toolbar"],
};
/// The character skills widget. The bars and the rows of the trained skills are places.
pub static SKILLS: Plan = Plan {
    id: "skills",
    actions: &[],
    slots: &[
        "header",
        "level",
        "level.value",
        "level.bar",
        "experience.value",
        "xp_rate",
        "xp_rate.value",
        "xp_boost",
        "xp_boost.value",
        "hit_points",
        "hit_points.value",
        "mana",
        "mana.value",
        "soul",
        "soul.value",
        "capacity",
        "capacity.value",
        "speed",
        "speed.value",
        "food",
        "food.value",
        "stamina",
        "stamina.value",
        "stamina.bar",
        "offline_training",
        "offline_training.value",
        "offline_training.bar",
        "skills",
    ],
};
/// The template of one trained skill in the skills widget.
pub static SKILLS_ROW: Plan = Plan {
    id: "skills_row",
    actions: &[],
    slots: &["label", "value", "bar"],
};
