#[test]
fn analyser_resolves_following_pages_and_new_items() -> TestResult {
    use oteryn_session::{
        analyser_catalogue::{ItemInfo, decode_request, encode_reply},
        analyser_transport::AnalyserItemCount,
    };
    use std::num::{NonZeroU16, NonZeroU32};
    let (mut app, outbox) = app()?;
    let items = (1000..1100)
        .map(|id| {
            Ok(AnalyserItemCount {
                item_type: NonZeroU32::new(id).ok_or("id")?,
                count: NonZeroU16::MIN,
            })
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: 2,
        base_revision: 2,
        new_revision: 3,
        value: vec![AnalyserFact::KillLoot {
            race: None,
            corpse_items: items,
            gold: 0,
        }],
    })]);
    select(&mut app, Tool::Loot)?;
    select(&mut app, Tool::Session)?;
    let reset = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, c)| (c.reset && c.tool == Tool::Session).then_some(entity))
        .ok_or("session reset")?;
    let panel = |app: &App| -> Result<_, Box<dyn std::error::Error>> {
        Ok(app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .analyser_panel())
    };
    let loot = panel(&app)?.loot;
    assert!((1000..1100).all(|id| loot.contains_key(&id)));
    app.world_mut().trigger(Activate { entity: reset });
    app.update();
    let reset_panel = panel(&app)?;
    assert!(reset_panel.loot.is_empty());
    let retained = &reset_panel
        .reports
        .get(Tool::Loot.key())
        .ok_or("retained loot report")?
        .loot;
    assert_eq!(retained.len(), loot.len());
    for (id, item) in loot {
        assert_eq!(retained.get(&id).map(|row| row.count), Some(item.count));
    }
    for _ in 0..10 {
        let command = {
            let mut commands = app.world_mut().non_send_mut::<tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>>();
            std::iter::from_fn(|| commands.try_recv().ok())
                .find_map(|command| match command {
                    crate::combat_input::PlayCommand::Feature(command) if command.kind == 734 => {
                        Some(command)
                    }
                    _ => None,
                })
                .ok_or("missing identity page")?
        };
        let ids = decode_request(&command.payload)?;
        let rows = ids
            .iter()
            .map(|id| ItemInfo {
                item_type: *id,
                name: format!("Item {id}"),
                coin_worth: 0,
            })
            .collect::<Vec<_>>();
        outbox.analyser_catalogue_result(&oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 3,
            status: oteryn_session::CommandStatus::Accepted,
            payload: encode_reply(&rows)?,
        });
        app.update();
        let panel = app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .analyser_panel();
        if panel.item_info.len() == 102 {
            break;
        }
    }
    assert_eq!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .analyser_panel()
            .item_info
            .len(),
        102
    );
    outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: 4,
        base_revision: 3,
        new_revision: 4,
        value: vec![AnalyserFact::SupplyUsed(AnalyserItemCount {
            item_type: NonZeroU32::new(2000).ok_or("id")?,
            count: NonZeroU16::MIN,
        })],
    })]);
    app.update();
    assert_eq!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .analyser_panel()
            .catalogue_pending,
        vec![2000]
    );
    Ok(())
}

#[test]
fn analyser_configuration_reaches_validated_goal_and_price_owners() -> TestResult {
    use bevy::text::EditableText;
    let (mut app, outbox) = app()?;
    select(&mut app, Tool::Session)?;
    outbox.analyser_catalogue_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: oteryn_session::CommandStatus::Accepted,
        payload: oteryn_session::analyser_catalogue::encode_reply(&[202, 203].map(|item_type| {
            oteryn_session::analyser_catalogue::ItemInfo {
                item_type,
                name: format!("Item {item_type}"),
                coin_worth: 0,
            }
        }))?,
    });
    app.update();
    let find = |app: &mut App, label: &str| -> Result<Entity, Box<dyn std::error::Error>> {
        app.world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| (text.0 == label).then_some(parent.parent()))
            .ok_or_else(|| format!("missing {label}").into())
    };
    let goal = find(&mut app, "Set XP goal")?;
    let mut fields = app
        .world_mut()
        .query_filtered::<Entity, With<EditableText>>()
        .iter(app.world())
        .collect::<Vec<_>>();
    fields.sort_by_key(|entity| entity.index());
    assert_eq!(fields.len(), 3);
    for (entity, value) in fields.iter().zip(["1000", "202", "10"]) {
        app.world_mut()
            .get_mut::<EditableText>(*entity)
            .ok_or("field")?
            .editor_mut()
            .set_text(value);
    }
    let price = find(&mut app, "Set loot value")?;
    app.world_mut().trigger(Activate { entity: goal });
    app.world_mut().trigger(Activate { entity: price });
    app.update();
    assert_eq!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .analyser_panel()
            .goal_xp,
        Some(1150)
    );
    app.update();
    let text = report(&mut app)?;
    assert!(text.contains("Priced balance: 107 gold"), "{text}");
    app.world_mut()
        .get_mut::<EditableText>(fields[0])
        .ok_or("field")?
        .editor_mut()
        .set_text("invalid");
    app.world_mut().trigger(Activate { entity: goal });
    app.update();
    assert_eq!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .analyser_panel()
            .goal_xp,
        Some(1150)
    );
    Ok(())
}

#[test]
fn boss_tracker_refreshes_cooldowns_after_browsing_gallery() -> TestResult {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::{boss_encounter::catalogue::Page, raw_feature::GatedCommandResult};
    use oteryn_client_ui::boss_encounter::Intent;
    let (mut app, outbox) = app()?;
    outbox.bevy_bosstiary_initialize();
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    link.boss_encounter_request(Intent::Catalogue);
    outbox.bevy_bosstiary_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_session::CommandStatus::Accepted,
        payload: Page {
            next: None,
            points: 0,
            entries: vec![],
        }
        .encode()
        .ok_or("page")?,
    });
    app.world_mut()
        .non_send_mut::<tokio::sync::mpsc::UnboundedReceiver<PlayCommand>>()
        .try_recv()?;
    select(&mut app, Tool::Bosses)?;
    {
        let mut commands = app
            .world_mut()
            .non_send_mut::<tokio::sync::mpsc::UnboundedReceiver<PlayCommand>>();
        assert!(std::iter::from_fn(|| commands.try_recv().ok()).any(|c| matches!(c, PlayCommand::Feature(c) if c.kind == 133 && !c.payload.starts_with(b"BCT1"))));
    }
    outbox.bevy_bosstiary_result(&GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: oteryn_session::CommandStatus::Accepted,
        payload: vec![8, 100],
    });
    app.update();
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(t, p)| (t.0 == "Refresh cooldowns").then_some(p.parent()))
        .ok_or("refresh")?;
    app.world_mut().trigger(Activate { entity });
    let mut commands = app
        .world_mut()
        .non_send_mut::<tokio::sync::mpsc::UnboundedReceiver<PlayCommand>>();
    assert!(std::iter::from_fn(|| commands.try_recv().ok()).any(
        |c| matches!(c, PlayCommand::Feature(c) if c.kind == 133 && !c.payload.starts_with(b"BCT1"))
    ));
    Ok(())
}

#[test]
fn parity_a_analyser_windows_and_resets_are_independent() -> TestResult {
    let (mut app, _) = app()?;
    select(&mut app, Tool::Loot)?;
    select(&mut app, Tool::Experience)?;
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<Overlay>>()
            .iter(app.world())
            .count(),
        2
    );
    let reset = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| {
            (control.tool == Tool::Loot && control.reset).then_some(entity)
        })
        .ok_or("loot reset")?;
    app.world_mut().trigger(Activate { entity: reset });
    app.update();
    let owner = app.world().non_send::<HostOwner>();
    let panel = owner.play.as_ref().ok_or("play")?.link.analyser_panel();
    assert_eq!(
        panel
            .reports
            .get(Tool::Loot.key())
            .ok_or("loot interval")?
            .gold,
        0
    );
    assert_eq!(panel.gold, 77);
    assert_eq!(panel.gained_xp, 150);
    assert_eq!(panel.supplies, 2);
    Ok(())
}

#[test]
fn parity_a_loot_reset_retains_xp_and_supplies() -> TestResult {
    let (mut app, _) = app()?;
    select(&mut app, Tool::Loot)?;
    let reset = control(&mut app, true)?;
    app.world_mut().trigger(Activate { entity: reset });
    app.update();
    let owner = app.world().non_send::<HostOwner>();
    let panel = owner.play.as_ref().ok_or("play")?.link.analyser_panel();
    assert_eq!(
        panel
            .reports
            .get(Tool::Loot.key())
            .ok_or("loot interval")?
            .gold,
        0
    );
    assert_eq!(panel.gold, 77);
    assert_eq!(panel.gained_xp, 150);
    assert_eq!(panel.supplies, 2);
    Ok(())
}

#[test]
fn boss_tracker_refreshes_cooldowns_after_pending_gallery_reply() -> TestResult {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::{boss_encounter::catalogue::Page, raw_feature::GatedCommandResult};
    use oteryn_client_ui::boss_encounter::Intent;
    let (mut app, outbox) = app()?;
    outbox.bevy_bosstiary_initialize();
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    link.boss_encounter_request(Intent::Catalogue);
    select(&mut app, Tool::Bosses)?;
    outbox.bevy_bosstiary_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_session::CommandStatus::Accepted,
        payload: Page {
            next: None,
            points: 0,
            entries: vec![],
        }
        .encode()
        .ok_or("page")?,
    });
    app.world_mut()
        .non_send_mut::<tokio::sync::mpsc::UnboundedReceiver<PlayCommand>>()
        .try_recv()?;
    app.update();
    {
        let mut commands = app
            .world_mut()
            .non_send_mut::<tokio::sync::mpsc::UnboundedReceiver<PlayCommand>>();
        assert!(std::iter::from_fn(|| commands.try_recv().ok()).any(|c| matches!(c, PlayCommand::Feature(c) if c.kind == 133 && !c.payload.starts_with(b"BCT1"))));
    }
    Ok(())
}

fn analyser_test_drop(outbox: &crate::play::Outbox, item: std::num::NonZeroU32) {
    outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: vec![AnalyserFact::KillLoot {
            race: Some(std::num::NonZeroU32::MIN),
            corpse_items: vec![oteryn_session::analyser_transport::AnalyserItemCount {
                item_type: item,
                count: std::num::NonZeroU16::MIN,
            }],
            gold: 0,
        }],
    })]);
}

fn catalogue_command(app: &mut App) -> Result<Vec<u32>, Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_session::analyser_catalogue::{COMMAND_TYPE_ANALYSER_ITEM_QUERY, decode_request};

    let mut commands = app.world_mut().non_send_mut::<tokio::sync::mpsc::UnboundedReceiver<PlayCommand>>();
    let command = std::iter::from_fn(|| commands.try_recv().ok())
        .find_map(|command| match command {
            PlayCommand::Feature(command) if command.kind == COMMAND_TYPE_ANALYSER_ITEM_QUERY => Some(command),
            _ => None,
        })
        .ok_or("automatic catalogue request")?;
    Ok(decode_request(&command.payload)?)
}

fn catalogue_identity_reply(outbox: &crate::play::Outbox, ids: &[u32], coin_worth: u64) -> TestResult {
    use oteryn_session::analyser_catalogue::{ItemInfo, encode_reply};

    let rows = ids.iter().map(|&item_type| ItemInfo {
        item_type,
        name: format!("Item {item_type}"),
        coin_worth,
    }).collect::<Vec<_>>();
    outbox.analyser_catalogue_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: oteryn_session::CommandStatus::Accepted,
        payload: encode_reply(&rows)?,
    });
    Ok(())
}

fn analyser_link(app: &App) -> Result<&crate::play::PlayLink, &'static str> {
    app.world().non_send::<HostOwner>().play.as_ref().map(|play| &play.link).ok_or("play")
}

#[test]
fn analyser_resolver_unblocks_cached_loot_with_panel_and_loot_messages_closed() -> TestResult {
    use std::num::NonZeroU32;

    let (mut app, outbox) = app()?;
    app.world_mut().non_send_mut::<HostOwner>().settings.preferences.game_window.loot_messages = false;
    outbox.bevy_drop_tracker_names();
    let gold = NonZeroU32::new(204).ok_or("gold")?;
    analyser_link(&app)?.analyser_auto_value("100");
    analyser_test_drop(&outbox, gold);
    analyser_test_drop(&outbox, NonZeroU32::MIN);
    assert!(!analyser_link(&app)?.analyser_panel().open);
    app.update();
    let ids = catalogue_command(&mut app)?;
    assert!(ids.contains(&gold.get()));
    assert_eq!(analyser_link(&app)?.analyser_panel().tracked_loot_receipts, 0);
    catalogue_identity_reply(&outbox, &ids, 1)?;
    let panel = analyser_link(&app)?.analyser_panel();
    assert_eq!(panel.tracked_loot_receipts, 1);
    assert_eq!(panel.pending_drop_alerts.front().map(|alert| alert.item), Some(1));
    Ok(())
}

#[test]
fn analyser_closed_frame_uses_shared_recent_history() -> TestResult {
    use std::num::NonZeroU32;

    let (mut app, outbox) = app()?;
    analyser_link(&app)?.analyser_auto_value("100");
    let item = NonZeroU32::new(204).ok_or("item")?;
    for _ in 0..=oteryn_client_ui::analyser::tracking::MAX_RECENT {
        analyser_test_drop(&outbox, item);
    }
    let before = analyser_link(&app)?.analyser_panel();
    app.update();
    let after = analyser_link(&app)?.analyser_panel();
    assert!(!after.open);
    assert!(std::ptr::eq(
        before.loot_drops.front().ok_or("history before frame")?,
        after.loot_drops.front().ok_or("history after frame")?,
    ));
    assert!(catalogue_command(&mut app)?.contains(&item.get()));
    Ok(())
}

fn save_session_loot_price(app: &mut App, price: &str) -> TestResult {
    use bevy::text::EditableText;

    let mut fields = app.world_mut().query::<(&ConfigField, &mut EditableText)>();
    for (field, mut text) in fields.iter_mut(app.world_mut()) {
        if field.1 == Tool::Session {
            match field.0 {
                1 => text.editor_mut().set_text("202"),
                2 => text.editor_mut().set_text(price),
                _ => continue,
            };
        }
    }
    click_caption(app, "Set loot value")
}

fn session_price_after_capture(cached: bool, received: &str, edited: &str, tracked: u64) -> TestResult {
    use std::num::NonZeroU32;

    let (mut app, outbox) = app()?;
    select(&mut app, Tool::Session)?;
    let initial = catalogue_command(&mut app)?;
    assert_eq!(initial, [202, 203]);
    if cached {
        catalogue_identity_reply(&outbox, &initial, 0)?;
        app.update();
    }
    save_session_loot_price(&mut app, received)?;
    analyser_link(&app)?.analyser_auto_value("100");
    if cached {
        analyser_test_drop(&outbox, NonZeroU32::new(204).ok_or("obstruction")?);
    }
    analyser_test_drop(&outbox, NonZeroU32::new(202).ok_or("priced item")?);
    assert_eq!(analyser_link(&app)?.analyser_panel().tracked_loot_receipts, 0);
    save_session_loot_price(&mut app, edited)?;
    if cached {
        let ids = catalogue_command(&mut app)?;
        assert_eq!(ids, [204]);
        catalogue_identity_reply(&outbox, &ids, 1)?;
    } else {
        catalogue_identity_reply(&outbox, &initial, 0)?;
    }
    let panel = analyser_link(&app)?.analyser_panel();
    assert_eq!(panel.loot_prices.get(&202).copied(), Some(edited.parse()?));
    assert_eq!(panel.tracked_loot_receipts, tracked);
    assert_eq!(panel.loot_tracked.contains(&202), tracked != 0);
    Ok(())
}

#[test]
fn analyser_session_price_control_keeps_cached_receipt_qualification() -> TestResult {
    session_price_after_capture(true, "150", "50", 1)?;
    session_price_after_capture(true, "50", "150", 0)
}

#[test]
fn analyser_session_price_control_keeps_uncached_receipt_qualification() -> TestResult {
    session_price_after_capture(false, "150", "50", 1)?;
    session_price_after_capture(false, "50", "150", 0)
}

#[test]
fn analyser_tracker_edits_preserve_already_earned_receipts() -> TestResult {
    use std::num::NonZeroU32;

    for action in ["Untrack item", "Remove all tracked items", "Start new session"] {
        let (mut app, outbox) = app()?;
        select(&mut app, Tool::LootTracker)?;
        let ids = catalogue_command(&mut app)?;
        catalogue_identity_reply(&outbox, &ids, 1)?;
        tracker_item(&mut app, "202")?;
        click_caption(&mut app, "Track item")?;
        analyser_link(&app)?.analyser_auto_value("100");
        analyser_test_drop(&outbox, NonZeroU32::new(204).ok_or("blocker")?);
        analyser_test_drop(&outbox, NonZeroU32::new(202).ok_or("tracked item")?);
        assert_eq!(analyser_link(&app)?.analyser_panel().tracked_loot_receipts, 0);

        if action == "Start new session" {
            select(&mut app, Tool::Hunting)?;
        }
        click_caption(&mut app, action)?;
        let ids = catalogue_command(&mut app)?;
        assert_eq!(ids, [204]);
        catalogue_identity_reply(&outbox, &ids, 1)?;
        let panel = analyser_link(&app)?.analyser_panel();
        assert_eq!(panel.tracked_loot_receipts, 1, "{action}");
        assert_eq!(panel.pending_drop_alerts.front().map(|alert| alert.item), Some(202), "{action}");
        assert_eq!(panel.loot_tracked.contains(&202), action == "Start new session");
    }
    Ok(())
}

fn cyclopedia_tracker_edit_before_replay(untrack: bool) -> TestResult {
    use bevy::ui_widgets::ValueChange;
    use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
    use oteryn_client_ui::inspection as wire;
    use std::num::NonZeroU32;

    let (mut app, outbox) = app()?;
    super::super::cyclopedia_items::install(&mut app);
    analyser_link(&app)?.bevy_item_details_selected(true);
    analyser_link(&app)?.item_catalogue_open();
    let page = |app: &App| -> TestResult {
        analyser_link(app)?.bevy_item_details_response(&ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: wire::encode_reply(&wire::Reply {
                status: 1,
                requests: vec![],
                catalogue: None,
                items: vec![wire::InspectedItem {
                    slot: 0,
                    definition_ref: 42,
                    count: 1,
                    tier: 0,
                    name: "Confirmed sword".into(),
                    attributes: vec![("Catalogue categories".into(), "Swords".into())],
                }],
            })
            .map_err(|error| format!("{error:?}"))?,
        });
        Ok(())
    };
    page(&app)?;
    app.update();
    // A search shows its first result.
    let world = app.world_mut();
    let search = world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, name)| {
            (name.as_str() == "cyclopedia.items.search").then_some(entity)
        })
        .ok_or("search field")?;
    world.trigger(ValueChange {
        source: search,
        value: "sword".to_owned(),
        is_final: false,
    });
    app.update();
    page(&app)?;
    app.update();
    let sword = NonZeroU32::new(42).ok_or("sword")?;
    analyser_link(&app)?.analyser_auto_value("100");
    analyser_test_drop(&outbox, NonZeroU32::new(204).ok_or("blocker")?);
    analyser_test_drop(&outbox, sword);
    for tracked in [true, false] {
        if !tracked && !untrack {
            continue;
        }
        let world = app.world_mut();
        let track = world
            .query::<(&Text, &ChildOf)>()
            .iter(world)
            .find_map(|(text, row)| {
                (text.0 == "Track drops of this item").then_some(row.parent())
            })
            .ok_or("tracking check box")?;
        world.trigger(ValueChange {
            source: track,
            value: tracked,
            is_final: true,
        });
        app.update();
        let panel = analyser_link(&app)?.analyser_panel();
        assert_eq!(panel.loot_tracked.contains(&42), tracked);
    }
    let ids = catalogue_command(&mut app)?;
    use oteryn_session::analyser_catalogue::{ItemInfo, encode_reply};
    let rows = ids.iter().map(|&item_type| ItemInfo {
        item_type,
        name: format!("Item {item_type}"),
        coin_worth: if item_type == sword.get() && untrack { 100 } else { 1 },
    }).collect::<Vec<_>>();
    outbox.analyser_catalogue_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: oteryn_session::CommandStatus::Accepted,
        payload: encode_reply(&rows)?,
    });
    let panel = analyser_link(&app)?.analyser_panel();
    assert_eq!(panel.loot_tracked.contains(&42), !untrack);
    assert_eq!(panel.tracked_loot_receipts, 0);
    assert!(panel.pending_drop_alerts.is_empty());
    Ok(())
}

#[test]
fn analyser_cyclopedia_track_does_not_earn_an_older_receipt() -> TestResult {
    cyclopedia_tracker_edit_before_replay(false)
}

#[test]
fn analyser_cyclopedia_untrack_survives_catalogue_replay() -> TestResult {
    cyclopedia_tracker_edit_before_replay(true)
}
