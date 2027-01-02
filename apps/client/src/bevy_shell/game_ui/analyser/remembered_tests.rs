//! What the player sets in the analysers, and how it comes back and goes away again.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, options_page::named, scenario};
use oteryn_client_ui::analyser::Panel;

fn panel(app: &App) -> Result<Panel, Box<dyn std::error::Error>> {
    let owner = app.world().non_send::<HostOwner>();
    Ok(owner.play.as_ref().ok_or("play")?.link.analyser_panel())
}

#[test]
fn analyser_settings_come_back_at_the_next_login_of_the_character() -> TestResult {
    let folder = tempfile::tempdir()?;
    let profile = folder.path().join("client.json");
    let (mut app, _outbox) = app_at(Some(profile.clone()))?;
    select(&mut app, Tool::Loot)?;
    let (_, mut field) = app
        .world_mut()
        .query::<(&ConfigField, &mut bevy::text::EditableText)>()
        .iter_mut(app.world_mut())
        .find(|(field, _)| field.0 == 6)
        .ok_or("rate editor")?;
    *field = bevy::text::EditableText::new("800");
    click_caption(&mut app, "Set loot/h target")?;
    click_caption(&mut app, "Loot rate graph")?;
    // Other widgets have a "Close" caption, too.
    let close = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| {
            (!control.reset && control.tool == Tool::Loot).then_some(entity)
        })
        .ok_or("close button")?;
    app.world_mut().trigger(Activate { entity: close });
    app.update();
    let configured = |app: &mut App| {
        let world = app.world_mut();
        world.query::<&ConfigField>().iter(world).next().is_some()
    };
    for _ in 0..3 {
        if configured(&mut app) {
            app.update();
        }
    }
    assert!(!configured(&mut app), "the closed analyser is gone");
    select(&mut app, Tool::LootTracker)?;
    tracker_item(&mut app, "202")?;
    click_caption(&mut app, "Track item")?;
    for _ in 0..2 {
        app.update();
    }

    let (next, _outbox) = app_at(Some(profile))?;
    let panel = panel(&next)?;
    assert_eq!(panel.display.targets.get(&Rate::Loot), Some(&800));
    assert!(!panel.display.visible(Section::LootGraph));
    assert!(panel.display.visible(Section::LootGauge));
    assert!(panel.loot_tracked.contains(&202));
    Ok(())
}

#[test]
fn a_hunt_report_without_a_path_goes_to_the_report_folder() -> TestResult {
    let folder = tempfile::tempdir()?;
    let (mut app, _outbox) = app_at(Some(folder.path().join("client.json")))?;
    select(&mut app, Tool::Hunting)?;
    click_caption(&mut app, "Save hunt report")?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while panel(&app)?.feedback != Some("Hunt report saved") {
        assert!(std::time::Instant::now() < deadline, "no report was saved");
        app.update();
        std::thread::yield_now();
    }
    let file = std::fs::read_dir(folder.path())?
        .filter_map(Result::ok)
        .find(|file| {
            let name = file.file_name();
            name.to_string_lossy().starts_with("Hunting_Session_")
        })
        .ok_or("report")?;
    assert!(std::fs::read_to_string(file.path())?.contains("Experience: 100 raw / 150 gained"));
    Ok(())
}

/// The right button on the row of a tracked item removes it, or all of them.
#[test]
fn the_right_button_removes_items_from_the_drop_tracker() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, outbox| {
                outbox.bevy_analyser_initialize();
                open(owner, Tool::LootTracker);
                let link = &owner.play.as_ref().ok_or("play")?.link;
                link.analyser_restore_settings(serde_json::json!({"tracked": [202, 203, 204]}));
                Ok(())
            })?;
            let row = |item: u32| move |app: &mut App| named(app, &format!("Tracked item {item}"));
            client.scroll_sidebar_to("the first item", row(202))?;
            client.player_right_click("the first item", row(202))?;
            client.choose("Remove")?;
            client.wait("the item gone", |app| row(202)(app).is_none())?;
            assert!(row(203)(&mut client.app).is_some());

            client.scroll_sidebar_to("the second item", row(203))?;
            client.player_right_click("the second item", row(203))?;
            client.choose("Remove All")?;
            client.wait("an empty tracker", |app| row(204)(app).is_none())?;
            assert!(client.link()?.analyser_panel().loot_tracked.is_empty());
        }
        Ok(())
    })
}

/// `items.lua` keeps the player's own values and the price source of each item.
#[test]
fn item_prices_come_back_at_the_next_login_of_the_character() -> TestResult {
    use oteryn_client_ui::analyser::PriceSource;
    let folder = tempfile::tempdir()?;
    let profile = folder.path().join("client.json");
    let (mut app, _outbox) = app_at(Some(profile.clone()))?;
    {
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        assert!(link.analyser_item_price_for(Tool::Loot, "202", "25"));
        assert!(link.analyser_item_price_for(Tool::Supply, "203", "40"));
    }
    for _ in 0..2 {
        app.update();
    }

    let (next, _outbox) = app_at(Some(profile))?;
    let panel = panel(&next)?;
    assert_eq!(panel.loot_prices.get(&202), Some(&25));
    assert_eq!(panel.loot_sources.get(&202), Some(&PriceSource::Own));
    assert_eq!(panel.supply_prices.get(&203), Some(&40));
    Ok(())
}

/// `XPAnalyser:setupLevel`: the bar is the part of the current level, whatever the hunt gave.
#[test]
fn the_experience_bar_shows_the_part_of_the_current_level() -> TestResult {
    let (mut app, outbox) = app()?;
    outbox.bevy_hud_skills_fixture()?;
    select(&mut app, Tool::Xp)?;
    app.update();
    let bar = app
        .world_mut()
        .query_filtered::<&Node, With<widgets::LevelBar>>()
        .single(app.world())?;
    assert_eq!(bar.width, percent(23.));
    Ok(())
}
