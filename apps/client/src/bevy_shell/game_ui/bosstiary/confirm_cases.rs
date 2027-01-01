//! Removing a boss slot asks first; a restored window loads its catalogue; scroll is kept.
use super::*;
use crate::combat_input::PlayCommand;
use oteryn_client_runtime::boss_encounter::{
    bosstiary_slots::{BossSlotReply, BossSlotRequest, SlotDetails},
    catalogue::{Entry, Page},
};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Fixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    crate::play::Outbox,
);

const BOSS: &str = "oteryn:creature.test_boss";

fn restored_window() -> Result<Fixture, Box<dyn std::error::Error>> {
    restored_window_after(|_| ())
}

fn restored_window_after(
    before_first_frame: impl FnOnce(&crate::play::PlayLink),
) -> Result<Fixture, Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    let (link, commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    outbox.bevy_bosstiary_initialize();
    before_first_frame(&link);
    let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = Phase::Playing;
    let mut preferences = owner.settings.preferences.clone();
    preferences.visible_panels.push("bosstiary".into());
    owner.settings.apply(preferences);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    Ok((app, commands, outbox))
}

fn page() -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    Ok(Page {
        next: None,
        points: 10,
        entries: vec![Entry {
            key: BOSS.into(),
            name: "Confirmed boss".into(),
            category: 1,
            kills: 5,
            thresholds: [5, 10, 20],
            points: [10, 30, 60],
            look: 1,
            object: false,
        }],
    }
    .encode()
    .ok_or("catalogue")?)
}

#[test]
fn restored_window_requests_its_catalogue_once() -> TestResult {
    let (mut app, mut commands, outbox) = restored_window()?;
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133),
        "the restored window never asked for its catalogue"
    );
    let mut refused = accepted(vec![]);
    refused.status = oteryn_session::CommandStatus::Rejected;
    outbox.bevy_bosstiary_result(&refused);
    for _ in 0..3 {
        app.update();
    }
    assert!(
        commands.try_recv().is_err(),
        "a refusal was retried forever"
    );
    Ok(())
}

#[test]
fn restored_window_asks_again_after_a_read_in_flight() -> TestResult {
    let (mut app, mut commands, outbox) = restored_window_after(|link| {
        link.boss_encounter_request(Intent::Refresh);
    })?;
    commands.try_recv()?;
    assert!(commands.try_recv().is_err());
    let mut refused = accepted(vec![]);
    refused.status = oteryn_session::CommandStatus::Rejected;
    outbox.bevy_bosstiary_result(&refused);
    app.update();
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133),
        "the restored window never asked for its catalogue"
    );
    Ok(())
}

fn slots(remove_fee: u64) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    Ok(BossSlotReply {
        details: Some(SlotDetails {
            progress: None,
            base_bonus: 4,
            bonuses: [4, 0],
            boosted: String::new(),
            now: 10,
        }),
        status: 0,
        unlocked: 1,
        bonus: 4,
        points: 10,
        remove_fee,
        ready_at_ms: 0,
        bosses: [BOSS.to_owned(), String::new()],
    }
    .encode()
    .ok_or("slots")?)
}

/// A restored window with the boss in slot 1 selected.
fn selected_slot() -> Result<Fixture, Box<dyn std::error::Error>> {
    let (mut app, mut commands, outbox) = restored_window()?;
    if commands.try_recv().is_err() {
        click(&mut app, Kind::Request(Intent::CatalogueRefresh))?;
        commands.try_recv()?;
    }
    outbox.bevy_bosstiary_result(&accepted(page()?));
    tab(&mut app, BossTab::Slots)?;
    // The first visit to the slots tab requests the server snapshot.
    commands.try_recv()?;
    outbox.bevy_bosstiary_result(&accepted(slots(5000)?));
    assert!(window_text(&mut app).contains("Slot 1:"));
    click(&mut app, Kind::Slot)?;
    Ok((app, commands, outbox))
}

#[test]
fn removing_a_boss_slot_waits_for_confirmation() -> TestResult {
    let (mut app, mut commands, _outbox) = selected_slot()?;
    click(&mut app, Kind::Request(Intent::SlotRemoveSelected))?;
    app.update();
    assert!(commands.try_recv().is_err(), "one click removed the boss");
    assert!(window_text(&mut app).contains("for 5000 gold?"));
    let confirm = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == "Confirm").then_some(parent.parent()))
        .ok_or("confirm button")?;
    app.world_mut().trigger(Activate { entity: confirm });
    let PlayCommand::Feature(remove) = commands.try_recv()? else {
        return Err("boss slot command".into());
    };
    assert_eq!(remove.kind, 491);
    assert_eq!(
        Some(remove.payload),
        BossSlotRequest::Detailed(Box::new(BossSlotRequest::Remove { slot: 1 })).encode()
    );
    Ok(())
}

#[test]
fn a_removal_question_is_withdrawn_when_it_no_longer_holds() -> TestResult {
    let (mut app, mut commands, outbox) = selected_slot()?;
    click(&mut app, Kind::Request(Intent::SlotRemoveSelected))?;
    assert!(window_text(&mut app).contains("for 5000 gold?"));
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .boss_encounter_request(Intent::SlotsDetailed);
    commands.try_recv()?;
    outbox.bevy_bosstiary_result(&accepted(slots(7000)?));
    assert!(
        !window_text(&mut app).contains("gold?"),
        "a new fee was not asked about again"
    );
    click(&mut app, Kind::Request(Intent::SlotRemoveSelected))?;
    assert!(window_text(&mut app).contains("for 7000 gold?"));
    for visible in [false, true] {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let mut preferences = owner.settings.preferences.clone();
        preferences
            .visible_panels
            .retain(|name| name != "bosstiary");
        if visible {
            preferences.visible_panels.push("bosstiary".into());
        }
        owner.settings.apply(preferences);
        app.update();
    }
    assert!(
        !window_text(&mut app).contains("gold?"),
        "the question survived closing the window"
    );
    Ok(())
}

#[test]
fn another_catalogue_page_has_its_own_scroll_position() -> TestResult {
    let (mut app, mut commands, outbox) = restored_window()?;
    commands.try_recv()?;
    let mut first = Page::decode(&page()?).ok_or("page")?;
    first.next = Some(7);
    outbox.bevy_bosstiary_result(&accepted(first.encode().ok_or("page")?));
    app.update();
    let key = |app: &mut App| {
        app.world_mut()
            .query_filtered::<&crate::bevy_shell::game_ui::install::RememberScroll, With<Window>>()
            .iter(app.world())
            .map(|scroll| scroll.1)
            .next()
            .ok_or("window")
    };
    let before = key(&mut app)?;
    click(&mut app, Kind::Request(Intent::CatalogueNext))?;
    commands.try_recv()?;
    outbox.bevy_bosstiary_result(&accepted(page()?));
    app.update();
    assert_ne!(key(&mut app)?, before);
    Ok(())
}

#[test]
fn window_keeps_its_scroll_position() -> TestResult {
    let (mut app, _commands, _outbox) = restored_window()?;
    let memory = app
        .world_mut()
        .query_filtered::<&crate::bevy_shell::game_ui::install::RememberScroll, With<Window>>()
        .iter(app.world())
        .count();
    assert_eq!(memory, 1);
    Ok(())
}

#[test]
fn card_sheets_keep_the_server_cursor_and_show_all_sixteen_bosses() -> TestResult {
    let (mut app, mut commands, outbox) = restored_window()?;
    commands.try_recv()?;
    let mut listing = Page::decode(&page()?).ok_or("catalogue")?;
    let example = listing.entries.pop().ok_or("example")?;
    listing.entries = (0..16)
        .map(|id| Entry {
            name: format!("Boss {id:02}"),
            key: format!("oteryn:creature.boss_{id}"),
            ..example.clone()
        })
        .collect();
    outbox.bevy_bosstiary_result(&accepted(listing.encode().ok_or("catalogue encoding")?));
    app.update();
    for target in [1, 0] {
        let entity = app
            .world_mut()
            .query::<(Entity, &SheetButton)>()
            .iter(app.world())
            .find_map(|(id, b)| (b.page == target).then_some(id))
            .ok_or("sheet")?;
        app.world_mut().trigger(Activate { entity });
        app.update();
        let keys: Vec<_> = app
            .world_mut()
            .query::<&TrackToggle>()
            .iter(app.world())
            .map(|r| r.key.clone())
            .collect();
        assert_eq!(keys.len(), 8);
        for id in target * 8..target * 8 + 8 {
            assert!(keys.contains(&format!("oteryn:creature.boss_{id}")));
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}
#[test]
fn card_selection_and_checkbox_change_follow_confirmed_rows() -> TestResult {
    let (mut app, mut commands, outbox) = restored_window()?;
    commands.try_recv()?;
    outbox.bevy_bosstiary_result(&accepted(two_boss_page().encode().ok_or("catalogue")?));
    app.update();
    let target = "oteryn:creature.morgaroth";
    let card = app
        .world_mut()
        .query::<(Entity, &SelectCard)>()
        .iter(app.world())
        .find_map(|(id, card)| (card.key == target).then_some(id))
        .ok_or("boss card")?;
    app.world_mut().trigger(Activate { entity: card });
    app.update();
    let shown = |app: &App| {
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .map(|p| p.link.boss_encounter_panel())
    };
    assert_eq!(shown(&app).ok_or("catalogue")?.fields[0], target);
    for value in [false, true] {
        let (source,checked)=app.world_mut().query_filtered::<(Entity,&Action,Has<bevy::ui::Checked>),With<bevy::ui_widgets::Checkbox>>()
            .iter(app.world()).find_map(|(id,a,c)|(a.kind==Kind::Stage(0)).then_some((id,c))).ok_or("stage")?;
        assert_ne!(checked, value);
        app.world_mut().trigger(bevy::ui_widgets::ValueChange {
            source,
            value,
            is_final: true,
        });
        app.update();
        let panel = shown(&app).ok_or("panel")?;
        assert_eq!(panel.hidden_stages & 1 == 0, value);
        assert_eq!(
            catalogue_cards(&panel).iter().any(|e| e.key == target),
            value
        );
    }
    Ok(())
}
