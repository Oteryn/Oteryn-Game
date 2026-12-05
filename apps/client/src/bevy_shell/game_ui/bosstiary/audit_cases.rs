use super::*;

#[test]
// DEFECT L13-307: expected A stale cooldown frame cannot change the newest expiry; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn bosstiary_cooldown_keeps_newest_expiry_when_an_old_timer_is_delayed_observed_defect_l13_307()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L13-307
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::boss_encounter::{
        BossCooldownEntry, COMMAND_TYPE_BOSS_COOLDOWNS, encode_bosstiary_list,
    };
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.bevy_bosstiary_initialize();
    let boss_key = "audit:cooldown";
    for (sequence, expiry) in [(2, 9_000), (1, 4_000)] {
        link.boss_encounter_request(Intent::Refresh);
        assert!(
            matches!(commands.try_recv()?, PlayCommand::Feature(command) if command.kind == COMMAND_TYPE_BOSS_COOLDOWNS)
        );
        let payload = encode_bosstiary_list(
            1_000,
            &[BossCooldownEntry {
                boss_key: boss_key.into(),
                available_at_unix_ms: expiry,
            }],
            false,
            &[],
            0,
            false,
        )
        .map_err(|error| format!("{error:?}"))?;
        let mut response = accepted(payload);
        response.command_id = sequence;
        response.server_sequence = sequence;
        outbox.bevy_bosstiary_result(&response);
        let snapshot = link
            .boss_encounter_panel()
            .snapshot
            .ok_or("cooldown snapshot")?;
        assert_eq!(snapshot.cooldowns, [(boss_key.into(), expiry)]);
    }
    Ok(())
}

#[test]
// DEFECT L13-308: expected the delayed catalogue to leave progress at 2 and the tracker to notify once.
fn bosstiary_entry_changed_keeps_second_progress_and_tracker_counts_it_once_observed_defect_l13_308()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L13-308
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::boss_encounter::catalogue::{Entry, Page};
    use oteryn_client_runtime::raw_feature::GatedCommandResult;
    use oteryn_session::cyclopedia_tracker::{
        TrackerEntry, TrackerSnapshot, encode_domain_snapshot,
    };
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.bevy_bosstiary_initialize();
    outbox.bevy_cyclopedia_tracker_initialize();
    let payload = |kills| {
        Page {
            next: None,
            points: kills,
            entries: vec![Entry {
                key: "audit:boss".into(),
                name: "Audit boss".into(),
                category: 1,
                kills,
                thresholds: [1, 2, 3],
                points: [10, 20, 30],
                look: 1,
                object: false,
            }],
        }
        .encode()
        .ok_or("catalogue encoding")
    };
    for (sequence, kills) in [(2, 2), (1, 1)] {
        link.boss_encounter_request(Intent::Catalogue);
        assert!(
            matches!(commands.try_recv()?, PlayCommand::Feature(command) if command.kind == 133)
        );
        outbox.bevy_bosstiary_result(&GatedCommandResult {
            command_id: sequence,
            server_sequence: sequence,
            status: oteryn_session::CommandStatus::Accepted,
            payload: payload(kills)?,
        });
        let catalogue = link.boss_encounter_panel().catalogue.ok_or("catalogue")?;
        assert_eq!(catalogue.entries[0].kills, kills);
        assert_eq!(catalogue.points, kills);
    }
    let mut owner = HostOwner::new(None)?;
    let settings = &mut owner.settings;
    settings.preferences.screenshots.on_boss_defeat = true;
    let now = std::time::Instant::now();
    for (kill_count, notify) in [(1, false), (2, true), (2, false)] {
        let tracked = TrackerSnapshot {
            boss: true,
            entries: vec![TrackerEntry {
                creature_key: "audit:boss".into(),
                kill_count,
                thresholds: [1, 2, 3],
                completed: false,
            }],
        };
        outbox.bevy_cyclopedia_tracker_push(
            encode_domain_snapshot(
                &TrackerSnapshot {
                    boss: false,
                    entries: vec![],
                },
                &tracked,
            )
            .ok_or("tracker snapshot encoding")?,
        );
        assert_eq!(
            link.cyclopedia_tracker_panel().bosstiary_snapshot,
            Some(tracked)
        );
        settings.prepare_screenshots(now, Some(&link));
        assert_eq!(settings.pending_screenshot_triggers()[2].is_some(), notify);
        settings.cancel_screenshot();
    }
    Ok(())
}

#[test]
fn bosstiary_reconnect_recovers_committed_slot_swap_and_exact_next_fee()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L12-221
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::boss_encounter::{
        BossActivityReply,
        bosstiary_slots::{BossSlotReply, BossSlotRequest, SlotDetails},
        encode_boss_activity_reply, encode_boss_key,
    };
    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    outbox.bevy_bosstiary_initialize();
    let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = Phase::Playing;
    crate::bevy_shell::ui::toolbar::open_toolbar(
        &mut owner,
        crate::bevy_shell::ui::Control::Panel("bosstiary"),
    );
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    let page = oteryn_client_runtime::boss_encounter::catalogue::Page {
        next: None,
        points: 10,
        entries: vec![oteryn_client_runtime::boss_encounter::catalogue::Entry {
            key: "oteryn:creature.test_boss".into(),
            name: "Confirmed boss".into(),
            category: 1,
            kills: 5,
            thresholds: [5, 10, 20],
            points: [10, 30, 60],
            look: 1,
            object: false,
        }],
    };
    outbox.bevy_bosstiary_result(&accepted(page.encode().ok_or("catalogue")?));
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
    assert!(window_text(&mut app).contains("Selected boss: Confirmed boss"));

    click(&mut app, Kind::Request(Intent::Enter))?;
    let PlayCommand::Feature(lever) = commands.try_recv()? else {
        return Err("boss lever command".into());
    };
    assert_eq!(
        (lever.capability, lever.kind, lever.payload),
        (
            117,
            178,
            encode_boss_key("oteryn:creature.test_boss").map_err(|e| format!("{e:?}"))?
        )
    );
    outbox.bevy_bosstiary_result(&accepted(
        encode_boss_activity_reply(&BossActivityReply::Accepted {
            handoff: HANDOFF,
            deadline_unix_ms: Some(90_000),
        })
        .map_err(|e| format!("{e:?}"))?,
    ));
    assert!(window_text(&mut app).contains("Boss entry accepted. Deadline: 90000"));
    for (kind, intent) in [(179, Intent::Defeated), (180, Intent::Timeout)] {
        click(&mut app, Kind::Request(intent))?;
        assert!(
            matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == kind && c.payload == encode_boss_key("oteryn:creature.test_boss").map_err(|e| format!("{e:?}"))?)
        );
        outbox.bevy_bosstiary_result(&accepted(
            encode_boss_activity_reply(&BossActivityReply::Accepted {
                handoff: HANDOFF,
                deadline_unix_ms: None,
            })
            .map_err(|e| format!("{e:?}"))?,
        ));
        assert!(window_text(&mut app).contains("Boss return accepted"));
    }

    let slots = |bosses: [&str; 2]| BossSlotReply {
        details: Some(SlotDetails {
            base_bonus: 4,
            bonuses: [4, 0],
            boosted: String::new(),
            now: 10,
        }),
        status: 0,
        unlocked: 1,
        bonus: 4,
        points: 10,
        remove_fee: 0,
        ready_at_ms: 0,
        bosses: bosses.map(str::to_owned),
    };
    click(&mut app, Kind::Request(Intent::SlotsDetailed))?;
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 491 && Some(c.payload.clone()) == BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query)).encode())
    );
    outbox.bevy_bosstiary_result(&accepted(slots(["", ""]).encode().ok_or("slots")?));
    assert!(window_text(&mut app).contains("Slot 1: Empty"));
    click(&mut app, Kind::Slot)?;
    app.world_mut()
        .query_filtered::<&mut bevy::text::EditableText, With<BossSearch>>()
        .single_mut(app.world_mut())?
        .editor_mut()
        .set_text("Confirmed");
    click(&mut app, Kind::Search)?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    outbox.bevy_bosstiary_result(&accepted(page.encode().ok_or("matched boss")?));
    app.update();
    click(&mut app, Kind::SlotBoss(false))?;
    click(&mut app, Kind::Request(Intent::SlotEquipSelected))?;
    let PlayCommand::Feature(equip) = commands.try_recv()? else {
        return Err("boss slot command".into());
    };
    assert_eq!(equip.kind, 491);
    assert_eq!(
        Some(equip.payload),
        BossSlotRequest::Detailed(Box::new(BossSlotRequest::Equip {
            slot: 1,
            boss: "oteryn:creature.test_boss".into(),
        }))
        .encode()
    );
    outbox.bevy_bosstiary_result(&accepted(
        slots(["oteryn:creature.test_boss", ""])
            .encode()
            .ok_or("slots")?,
    ));
    assert!(window_text(&mut app).contains("> Slot 1: Confirmed boss | +4% equipment loot"));
    Ok(())
}

#[test]
fn reconnect_snapshot_wins_over_reordered_boss_progress_and_cooldown()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L12-220
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::boss_encounter::{
        BossCooldownEntry, BosstiaryProgressEntry, COMMAND_TYPE_BOSS_COOLDOWNS,
        encode_bosstiary_list,
    };
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.bevy_bosstiary_initialize();
    let key = "audit:reconnect-boss";
    let snapshot = |sequence, kills, expiry| {
        let payload = encode_bosstiary_list(
            1_000,
            &[BossCooldownEntry {
                boss_key: key.into(),
                available_at_unix_ms: expiry,
            }],
            false,
            &[BosstiaryProgressEntry {
                boss_key: key.into(),
                kill_count: kills,
            }],
            kills * 10,
            false,
        )
        .map_err(|error| format!("{error:?}"))?;
        let mut result = accepted(payload);
        result.command_id = sequence;
        result.server_sequence = sequence;
        Ok::<_, Box<dyn std::error::Error>>(result)
    };
    let older = snapshot(1, 1, 2_000)?;
    link.boss_encounter_request(Intent::Refresh);
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(command) if command.kind == COMMAND_TYPE_BOSS_COOLDOWNS)
    );
    outbox.bevy_bosstiary_result(&snapshot(2, 2, 3_000)?);
    let before = link
        .boss_encounter_panel()
        .snapshot
        .ok_or("original snapshot")?;
    assert_eq!(before.progress, [(key.into(), 2)]);
    assert_eq!(before.cooldowns, [(key.into(), 3_000)]);
    link.boss_encounter_request(Intent::Refresh);
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(command) if command.kind == COMMAND_TYPE_BOSS_COOLDOWNS)
    );

    let (reconnected, mut reconnect_commands, reconnect_outbox) = crate::play::play_channel();
    reconnect_outbox.bevy_bosstiary_initialize();
    reconnected.boss_encounter_request(Intent::Refresh);
    assert!(
        matches!(reconnect_commands.try_recv()?, PlayCommand::Feature(command) if command.kind == COMMAND_TYPE_BOSS_COOLDOWNS)
    );
    reconnect_outbox.bevy_bosstiary_result(&snapshot(3, 3, 4_000)?);
    outbox.bevy_bosstiary_result(&older);
    let retired = link
        .boss_encounter_panel()
        .snapshot
        .ok_or("retired snapshot")?;
    assert_eq!(retired.progress, [(key.into(), 1)]);
    assert_eq!(retired.cooldowns, [(key.into(), 2_000)]);
    let panel = reconnected.boss_encounter_panel();
    let latest = panel.snapshot.ok_or("reconnect snapshot")?;
    assert_eq!(latest.progress, [(key.into(), 3)]);
    assert_eq!(latest.cooldowns, [(key.into(), 4_000)]);
    assert_eq!(latest.points, 30);
    assert!(!panel.pending);
    Ok(())
}
