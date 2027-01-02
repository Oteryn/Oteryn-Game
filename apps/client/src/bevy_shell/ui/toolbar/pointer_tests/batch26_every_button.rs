//! S117: every entry of the control table under a real pointer. The click opens the window the
//! entry names and no other; the next click closes it again. The loop runs over the grid's own
//! table, so a new entry needs its window in `windows` or `window_of` before this passes.
use super::*;
use crate::{
    bevy_shell::{
        game_ui::PreyTracker,
        owner::BossTab,
        ui::toolbar::{forms::FORMS, grid::entries},
    },
    play::{FeatureForm, PlayLink},
};
use bevy::picking::events::PointerClick;
use std::collections::BTreeMap;

const PARTS: usize = 4;
/// The frames in which a second window could still follow the first one.
const AFTER: usize = 5;

/// The window an entry opens, where another entry shares it; `None` opens nothing by itself.
pub(super) fn window_of(id: &'static str) -> Option<&'static str> {
    match id {
        // The guide pages are tabs of the Compendium, the kill counts one of the analysers.
        "tibia.player_guide" => Some("shell.notices"),
        "tibia.kill_tracker" => Some("analyser report"),
        // Without an NPC to talk to there is no trade.
        "npc" => None,
        _ => Some(id),
    }
}

/// The on-screen name of the windows that carry one, by entry.
fn layer_of(id: &str) -> Option<&'static str> {
    Some(match id {
        "bestiary" => "bestiary",
        "bosstiary" | "tibia.boss_slots" => "bosstiary",
        "forge" => "forge",
        "highscores" => "highscores",
        "houses" => "houses",
        "imbuing" => "imbuing",
        "map" => "satellite_map",
        "outfit" => "outfit",
        "rewards" => "reward_wall",
        "shell.depot" => "depot",
        "shell.loot" => "quick_loot",
        "shell.market" => "market",
        "shell.quests" => "journal",
        "shell.social" => "team_finder",
        "shell.store_inbox" => "store_inbox",
        "stash" => "stash",
        "Store" => "store",
        "tasks" => "task_board",
        "wheel" => "wheel",
        _ => return None,
    })
}

fn form_open(link: &PlayLink, title: &str) -> bool {
    FeatureForm::all()
        .iter()
        .any(|form| form.title(link) == title && link.feature_form_view(*form).open)
}

/// The named windows on the screen.
pub(super) fn layers(app: &mut App) -> Vec<&'static str> {
    let world = app.world_mut();
    world
        .query::<(&WindowLayer, &InheritedVisibility, &Node)>()
        .iter(world)
        .filter(|(_, visibility, node)| visibility.get() && node.display != Display::None)
        .map(|(layer, ..)| layer.0)
        .collect()
}

/// Whether a sidebar pane of this name is laid out.
fn pane(app: &mut App, title: &str) -> bool {
    let world = app.world_mut();
    world
        .query::<(&Name, &ComputedNode)>()
        .iter(world)
        .any(|(name, node)| name.as_str() == title && node.size().cmpgt(Vec2::ZERO).all())
}

/// Whether this text is laid out.
fn text(app: &mut App, wanted: &str) -> bool {
    let world = app.world_mut();
    world
        .query::<(&Text, &ComputedNode)>()
        .iter(world)
        .any(|(text, node)| text.0 == wanted && node.size().cmpgt(Vec2::ZERO).all())
}

/// What every entry of the table governs, by the entry's id.
pub(super) fn windows(app: &mut App) -> BTreeMap<&'static str, bool> {
    let layers = layers(app);
    let mut open = BTreeMap::from([
        ("houses", layers.contains(&"houses")),
        ("map", layers.contains(&"satellite_map")),
        ("shell.analysers", pane(app, "Analytics Selector")),
        ("shell.skills", pane(app, "Skills")),
        ("shell.spells", text(app, "Spell List")),
        (
            "tibia.manage_shortcuts",
            app.world().resource::<Manager>().open,
        ),
        (
            "tibia.prey_widget",
            app.world().resource::<PreyTracker>().visible.is_some(),
        ),
    ]);
    let owner = app.world().non_send::<HostOwner>();
    let Some(play) = &owner.play else {
        return open;
    };
    let link = &play.link;
    let preferences = &owner.settings.preferences;
    let bosses = preferences.panel_visible("bosstiary");
    let slots = owner.boss_tab == BossTab::Slots;
    let trackers = link.cyclopedia_tracker_panel();
    let reports = link.player_report_panel();
    let discovery = link.discovery_panel();
    open.extend([
        ("Store", link.store_panel().open),
        ("analyser report", link.analyser_panel().open),
        ("bars", preferences.action_bar.visible),
        ("battle", preferences.panel_visible("battle")),
        ("bestiary", link.charm_progression_panel().open),
        ("bestiary_tracker", trackers.bestiary_widget_open),
        ("bosstiary", bosses && !slots),
        ("bosstiary_tracker", trackers.bosstiary_widget_open),
        ("bug", reports.bug.open),
        ("chat", preferences.panel_visible("chat")),
        ("cyclopedia", link.cyclopedia_character_panel().open),
        ("forge", link.item_forge_panel().open),
        (
            "highscores",
            owner.controls.highscores_generation == Some(owner.generation()),
        ),
        ("imbuing", link.imbue_panel().open),
        ("inventory", preferences.panel_visible("inventory")),
        ("memorial", link.appearance_panel().memorial.open),
        ("minimap", preferences.panel_visible("minimap")),
        ("outfit", link.appearance_panel().open),
        (
            "tibia.task_tracker",
            owner.task_tracker == Some(owner.generation()),
        ),
        ("premium", form_open(link, "Oteryn Premium overview")),
        ("prey", link.prey_panel().open),
        ("private", form_open(link, "Private channels")),
        ("proficiency", link.weapon_proficiency_is_open()),
        ("report", reports.open),
        ("returner", link.daily_reward_panel().returner_open),
        ("rewards", link.daily_reward_panel().open),
        ("sanctions", link.sanctions_panel().open),
        (
            "shell.change_channel",
            owner.dialogs.active() && link.channel_switch_panel().open,
        ),
        (
            "shell.cyclopedia_map",
            link.cyclopedia_map_panel().geometry.open,
        ),
        ("shell.depot", link.depot_panel().open),
        ("shell.inspection", link.inspection_panel().open),
        ("shell.loot", discovery.loot.open),
        ("shell.market", link.market_panel().open),
        ("shell.notices", link.notices_panel().open),
        ("shell.party", link.party_is_open()),
        ("shell.quests", link.window_open("0016-quest-log-open")),
        ("shell.social", discovery.teams.open),
        (
            "shell.store_inbox",
            link.cyclopedia_character_panel().inbox_items.open,
        ),
        ("shell.unjustified_points", link.party_skull_panel().open),
        ("stash", link.stash_panel().open),
        ("tasks", link.task_board_panel().open),
        ("tibia.boss_slots", bosses && slots),
        ("tibia.friends", form_open(link, "Account Friends")),
        ("tibia.imbuement_tracker", link.imbue_panel().tracker_open),
        ("tibia.lens_help", link.lens_active()),
        ("tibia.quest_tracker", link.quest_tracker_visible()),
        (
            "vip",
            preferences.panel_visible("vip") || link.vip_is_open(),
        ),
        ("wheel", link.wheel_panel().open),
    ]);
    // The generic windows.
    open.extend(FORMS.iter().filter_map(|(id, ..)| {
        let form = FeatureForm::of_button(id)?;
        Some((*id, link.feature_form_view(form).open))
    }));
    open
}

/// The entries whose window is not as it was before.
pub(super) fn changed(app: &mut App, before: &BTreeMap<&'static str, bool>) -> Vec<&'static str> {
    windows(app)
        .into_iter()
        .filter(|(id, open)| before.get(id) != Some(open))
        .map(|(id, _)| id)
        .collect()
}

/// Clicks one entry in a new client, and once more where a click closes the window too.
fn click_twice(id: &'static str) -> TestResult {
    let mut client = Client::new(SIZES[1], |owner, outbox| {
        // The only button of the grid; the Store stands beside it.
        owner.settings.preferences.toolbar_order = Some(vec![id.to_owned()]);
        outbox.bevy_report_selected(true);
        outbox.bevy_analyser_initialize();
        // Without prey in the session the tracker closes at once.
        outbox.bevy_prey_initialize(true);
        Ok(())
    })?;
    let place = client.reach(id, |app| find(app, id))?;
    let before = windows(&mut client.app);
    let wanted = window_of(id);
    if let Some(window) = wanted
        && !before.contains_key(window)
    {
        return Err("no window is known for this entry".into());
    }
    client.click(id, |app| find(app, id))?;
    if let Some(window) = wanted {
        client.wait("its window to open", |app| {
            changed(app, &before).contains(&window)
        })?;
    }
    for _ in 0..AFTER {
        client.app.update();
    }
    let opened = changed(&mut client.app, &before);
    if opened != wanted.into_iter().collect::<Vec<_>>() {
        return Err(format!("the click changed {opened:?}, not {wanted:?}").into());
    }
    let shown = layers(&mut client.app);
    if let Some(layer) = layer_of(id)
        && shown != [layer]
    {
        return Err(format!("{shown:?} on the screen, not {layer}").into());
    }
    if wanted.is_none() {
        return Ok(());
    }
    if id == "tibia.lens_help" || super::super::closing::DIMMED.contains(&id) {
        // The help or the dimmed background lies over the button and takes the click.
        client.player_click_at(place)?;
    } else {
        client.click(id, |app| find(app, id))?;
    }
    client
        .wait("the second click to close it", |app| {
            changed(app, &before).is_empty()
        })
        .map_err(|error| {
            let left = changed(&mut client.app, &before);
            format!("{error}; still changed: {left:?}").into()
        })
}

fn part(part: usize) -> TestResult {
    scenario(move || {
        let ids = entries().map(|(_, id, _)| id).chain(["Store"]);
        let faults: Vec<String> = ids
            .skip(part)
            .step_by(PARTS)
            .filter_map(|id| {
                let fault = click_twice(id).err()?;
                Some(format!("{id}: {fault}"))
            })
            .collect();
        if faults.is_empty() {
            Ok(())
        } else {
            Err(faults.join("\n").into())
        }
    })
}

#[test]
fn every_button_opens_and_closes_its_own_window_part_1_of_4() -> TestResult {
    part(0)
}

#[test]
fn every_button_opens_and_closes_its_own_window_part_2_of_4() -> TestResult {
    part(1)
}

#[test]
fn every_button_opens_and_closes_its_own_window_part_3_of_4() -> TestResult {
    part(2)
}

#[test]
fn every_button_opens_and_closes_its_own_window_part_4_of_4() -> TestResult {
    part(3)
}

#[test]
fn the_buttons_of_the_other_windows_work_beside_the_bug_report() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |owner, _| {
            owner.settings.preferences.toolbar_order = Some(vec!["bug".into(), "forge".into()]);
            Ok(())
        })?;
        let before = windows(&mut client.app);
        let forge = client.reach("forge", |app| find(app, "forge"))?;
        let bug = client.reach("bug", |app| find(app, "bug"))?;
        client.click("forge", |app| find(app, "forge"))?;
        client.wait("the forge", |app| changed(app, &before) == ["forge"])?;
        client.click("bug", |app| find(app, "bug"))?;
        client.wait("the report over it", |app| {
            changed(app, &before) == ["bug", "forge"]
        })?;
        client.player_click_at(forge)?;
        for _ in 0..AFTER {
            client.app.update();
        }
        assert_eq!(changed(&mut client.app, &before), ["bug"]);
        client.player_click_at(bug)?;
        client.wait("the report to close too", |app| {
            changed(app, &before).is_empty()
        })
    })
}

/// Every entity a pointer click reached.
#[derive(Resource, Default)]
struct Clicked(Vec<Entity>);

/// The Premium overview has no key; its button is the player's way in. The button takes the click
/// for itself, opens the window and asks the server once.
#[test]
fn the_premium_button_consumes_the_click_and_opens_the_overview() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |owner, _| {
            owner.settings.preferences.toolbar_order = Some(vec!["premium".into()]);
            Ok(())
        })?;
        client.app.init_resource::<Clicked>().add_observer(
            |click: On<PointerClick>, mut clicked: ResMut<Clicked>| clicked.0.push(click.entity),
        );
        client.reach("premium", |app| find(app, "premium"))?;
        let button = find(&mut client.app, "premium").ok_or("the Premium button")?;
        let around = client
            .app
            .world()
            .get::<ChildOf>(button)
            .ok_or("the grid of the button")?
            .parent();
        assert!(!form_open(client.link()?, "Oteryn Premium overview"));
        // Offered only now: the skills panel reads it by itself at the start and every 30 s.
        client.outbox.premium_game_initialize(true);
        client.drain();
        client.click("premium", |app| find(app, "premium"))?;
        let clicked = &client.app.world().resource::<Clicked>().0;
        assert!(clicked.contains(&button), "{clicked:?}");
        assert!(!clicked.contains(&around), "the click went past the button");

        client.wait("the Premium overview", |app| {
            text(app, "Oteryn Premium overview")
        })?;
        assert!(form_open(client.link()?, "Oteryn Premium overview"));
        let read = |command| match command {
            PlayCommand::Feature(command) if command.capability == 97 => Some(command),
            _ => None,
        };
        let command = client.command("Premium overview", read)?;
        assert_eq!((command.kind, command.payload.as_slice()), (113, &[5][..]));
        while let Ok(command) = client.commands.try_recv() {
            assert!(read(command).is_none(), "the overview was read twice");
        }
        Ok(())
    })
}
