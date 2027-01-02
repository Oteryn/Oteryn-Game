//! What the prey window and its tracker show and do as Tibia's own do.
use super::*;
use crate::{combat_input::PlayCommand, play::Outbox};
use oteryn_client_runtime::npc_shop::resources;
use oteryn_session::{CommandStatus, GatedCommandResult};

fn hover(app: &mut App, name: &str) -> Result<String, Box<dyn std::error::Error>> {
    let entity = named(app, name)?;
    let hover = app.world().get::<parts::HoverText>(entity);
    Ok(hover.ok_or("no hover text")?.0.clone())
}

/// The server answers how much gold the character has.
fn count(app: &mut App, carried_gold: u64, bank_gold: u64) {
    let outbox = app.world().non_send::<Outbox>();
    outbox.bevy_market_funds_asked();
    outbox.market_funds_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: resources::encode_reply(&resources::ResourceBalances {
            bank_gold,
            carried_gold,
            ..default()
        }),
    });
    app.update();
}

fn shows(app: &mut App, wanted: &str) -> bool {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| text.0 == wanted)
}

#[test]
fn the_footer_shows_the_gold_and_asks_for_it_when_the_window_opens() -> TestResult {
    let (mut app, mut commands) = fixture()?;
    assert!(named(&mut app, "prey.gold").is_err());
    count(&mut app, 234_567, 1_000_000);
    named(&mut app, "prey.gold")?;
    assert!(shows(&mut app, "1,234,567"));

    app.world()
        .non_send::<Outbox>()
        .bevy_market_resources_selected();
    click(&mut app, Kind::Close)?;
    app.update();
    assert!(commands.try_recv().is_err());
    let host = app.world().non_send::<HostOwner>();
    host.play.as_ref().ok_or("play")?.link.prey_set_open(true);
    app.update();
    app.update();
    let PlayCommand::Feature(query) = commands.try_recv()? else {
        return Err("the gold was not asked for".into());
    };
    assert_eq!(query.kind, resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY);
    assert!(commands.try_recv().is_err(), "asked once");
    Ok(())
}

#[test]
fn a_list_reroll_without_the_gold_is_off() -> TestResult {
    // The character is on level 30, so a list costs 6000 gold.
    let (mut app, mut commands) = fixture_level(5, i64::MAX as u64, true)?;
    let received_at = observe_server_time(&app, 50)?;
    app.insert_resource(RerollClock(Box::new(move || received_at)));
    app.update();
    for (gold, off) in [(5_999, true), (6_000, false)] {
        count(&mut app, gold, 0);
        let button = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(entity, action)| (action.kind == Kind::Reroll(2)).then_some(entity))
            .ok_or("reroll")?;
        let disabled = app.world().get::<InteractionDisabled>(button).is_some();
        assert_eq!(disabled, off, "{gold}");
        click(&mut app, Kind::Reroll(2))?;
        app.update();
        let asked = app.world().resource::<State>().confirmation;
        assert_eq!(asked, (!off).then_some(2), "{gold}");
    }
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn a_bonus_shows_its_grade_in_stars() -> TestResult {
    let (mut app, _commands) = fixture()?;
    let stars = named(&mut app, "prey.grade.1")?;
    let grade = app.world().get::<hunted::Grade>(stars).ok_or("grade")?;
    assert_eq!(grade.0, 7);
    let drawn = app.world().get::<Children>(stars).map_or(0, |c| c.len());
    assert_eq!(drawn, 10);
    Ok(())
}

#[test]
fn the_tracker_row_explains_the_bonus_and_has_a_time_bar() -> TestResult {
    let (mut app, _commands) = fixture()?;
    click(&mut app, Kind::ToggleTracker)?;
    app.update();
    assert_eq!(
        hover(&mut app, "prey.tracker.slot.1")?,
        "Creature: Dragon\nDuration: 01:01\nValue: 7/10\nType: Damage Boost\nYou deal +19% extra damage against your prey creature.\n\nClick in this window to open the prey dialog."
    );
    assert_eq!(
        hover(&mut app, "prey.tracker.slot.2")?,
        "Inactive Prey.\n\nClick in this window to open the prey dialog."
    );
    for (slot, left) in [(1, 3660), (2, 0)] {
        let bar = named(&mut app, &format!("prey.tracker.time.{slot}"))?;
        let bar = app.world().get::<parts::Progress>(bar).ok_or("bar")?;
        assert_eq!((bar.value, bar.max), (left, 7200));
    }
    Ok(())
}

#[test]
fn a_cut_name_is_whole_in_its_hover_text() -> TestResult {
    let (mut app, _commands) = fixture()?;
    assert_eq!(hover(&mut app, "prey.candidate.2.1")?, "Rat");
    assert!(shows(&mut app, "Rat"));
    assert_eq!(names::fitted("Giant Spider", 62.), "Giant S…");
    Ok(())
}

#[test]
fn the_list_of_every_creature_has_two_colours_and_hover_texts() -> TestResult {
    let (mut app, _commands) = fixture()?;
    pick(&mut app, "dragon", "oteryn:creature.dragon_lord")?;
    let name = hover(&mut app, "prey.catalogue.oteryn:creature.dragon_lord")?;
    assert_eq!(name, "Dragon Lord");
    let chosen = named(&mut app, "prey.catalogue.oteryn:creature.dragon_lord")?;
    let list = app.world().get::<ChildOf>(chosen).ok_or("list")?.parent();
    let rows = app.world().get::<Children>(list).ok_or("rows")?;
    let colours: Vec<_> = rows
        .iter()
        .filter(|row| *row != chosen)
        .filter_map(|row| app.world().get::<BackgroundColor>(row))
        .map(|colour| colour.0)
        .collect();
    let first = *colours.first().ok_or("no other dragon")?;
    assert_ne!(first, Color::NONE);
    assert!(colours.iter().any(|colour| *colour != first));
    Ok(())
}

#[test]
fn a_store_button_asks_for_the_prey_offers() -> TestResult {
    let (mut app, mut commands) = fixture()?;
    click_caption(&mut app, "Get Wildcards in Store")?;
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::ServerMechanic(_)
    ));
    let host = app.world().non_send::<HostOwner>();
    let store = host.play.as_ref().ok_or("play")?.link.store_panel();
    assert!(store.open);
    assert_eq!(store.browser.search, "Prey");
    Ok(())
}

#[test]
fn a_locked_second_slot_offers_the_store_and_premium() -> TestResult {
    use oteryn_client_ui::prey::{CommandStatus, PreyResponse, prey};
    let (mut app, mut commands) = fixture()?;
    named(&mut app, "prey.unlock.store.3")?;
    let mut reply = prey_reply(5, 0);
    let slot = reply.slots.get_mut(1).ok_or("slot 2")?;
    slot.state = 0;
    slot.creatures.clear();
    click(&mut app, Kind::Refresh)?;
    assert!(commands.try_recv().is_ok());
    let payload = prey::encode_reply(&reply).map_err(|error| format!("{error:?}"))?;
    app.world()
        .non_send::<Outbox>()
        .bevy_prey_result(&PreyResponse {
            request: prey::Request::Query,
            status: CommandStatus::Accepted,
            payload,
            current: None,
        });
    app.update();
    named(&mut app, "prey.unlock.store.2")?;
    assert!(named(&mut app, "prey.unlock.premium.3").is_err());
    let premium = named(&mut app, "prey.unlock.premium.2")?;
    app.world_mut().trigger(Activate { entity: premium });
    let host = app.world().non_send::<HostOwner>();
    let link = &host.play.as_ref().ok_or("play")?.link;
    assert!(link.store_panel().open && !link.prey_panel().open);
    Ok(())
}
