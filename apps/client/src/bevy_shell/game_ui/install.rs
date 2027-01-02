//! Installation of the shared in-game presentations.
mod layout_gate;
use super::{
    actions, amount_slider, analyser, bestiary, bosstiary, bug_report, chat, coin_market,
    container_tools, cyclopedia, cyclopedia_items, cyclopedia_map, cyclopedia_tracker, depot,
    dialog, feature_dialogs, feature_forms, forge, highscores, hotkeys, hud, hud_panes,
    imbuement_tracker, imbuing, inventory, item_details, journal, layout, map_zoom, market,
    minimap, modal, npc_shop, options, outfit, parts, party, prey, proficiency, project,
    projection, quick_loot, reward_calendar, reward_wall, rule_violation, satellite_map, stash,
    store, store_inbox, task_board, task_tracker, team_finder, trade, tutorial, unjustified_points,
    wheel,
};
use bevy::prelude::*;

pub(in crate::bevy_shell) fn install(app: &mut App) {
    layout_gate::install(app);
    dialog::install(app);
    bosstiary::install(app);
    actions::install(app);
    amount_slider::install(app);
    bestiary::install(app);
    bug_report::install(app);
    chat::install(app);
    coin_market::install(app);
    container_tools::install(app);
    cyclopedia::install(app);
    cyclopedia_items::install(app);
    cyclopedia_map::install(app);
    cyclopedia_tracker::install(app);
    analyser::install(app);
    depot::install(app);
    feature_dialogs::install(app);
    feature_forms::install(app);
    highscores::install(app);
    forge::install(app);
    hotkeys::install(app);
    hud::install(app);
    hud_panes::install(app);
    imbuement_tracker::install(app);
    imbuing::install(app);
    inventory::install(app);
    item_details::install(app);
    journal::install(app);
    super::spell_dock::install(app);
    layout::install(app);
    map_zoom::install(app);
    market::install(app);
    minimap::install(app);
    modal::install(app);
    crate::bevy_shell::pending_text::install(app);
    npc_shop::install(app);
    options::install(app);
    outfit::install(app);
    parts::install(app);
    party::install(app);
    prey::install(app);
    proficiency::install(app);
    quick_loot::install(app);
    task_board::install(app);
    task_tracker::install(app);
    stash::install(app);
    rule_violation::install(app);
    store::install(app);
    store_inbox::install(app);
    satellite_map::install(app);
    reward_calendar::install(app);
    reward_wall::install(app);
    super::row_menu::install(app);
    team_finder::install(app);
    trade::install(app);
    unjustified_points::install(app);
    wheel::install(app);
    tutorial::install(app);
    app.add_systems(
        Update,
        (
            projection::prepare_item_appearances.before(super::super::scene::project),
            projection::item_appearances.after(super::super::scene::project),
            projection::project_regions.after(project),
        ),
    );
}
