use super::{tests::fixture, *};
use oteryn_session::{
    ActorCooldown, ActorCooldownKind, ActorCooldowns, AppliedDelta, SessionEvent,
};

#[path = "cooldown_tests/live_shade.rs"]
mod live_shade;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn named(app: &mut App, wanted: &str) -> Option<Entity> {
    app.world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == wanted).then_some(entity))
}

fn replace(
    app: &mut App,
    outbox: &crate::play::Outbox,
    revision: u64,
    now: u64,
    entries: Vec<ActorCooldown>,
) -> TestResult {
    render_events(
        app,
        outbox,
        vec![SessionEvent::ActorCooldowns(AppliedDelta {
            server_sequence: revision,
            base_revision: revision - 1,
            new_revision: revision,
            value: oteryn_session::ActorCooldownUpdate {
                value: ActorCooldowns {
                    server_now_ms: now,
                    rtt_ms: None,
                    entries,
                },
                received_at: std::time::Instant::now(),
                snapshot: true,
            },
        })],
    )
}

fn render_events(
    app: &mut App,
    outbox: &crate::play::Outbox,
    events: Vec<SessionEvent>,
) -> TestResult {
    outbox.push(events);
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view.tick(&play.link).map_err(|_| "tick")?;
    }
    app.update();
    Ok(())
}

/// The share of each icon that is still dark, in percent.
fn dark_shares(app: &mut App) -> Vec<f32> {
    app.world_mut()
        .query::<(&Name, &BackgroundGradient)>()
        .iter(app.world())
        .filter(|(name, _)| name.as_str() == "Cooldown remaining")
        .filter_map(|(_, shade)| cooldown::swept(shade))
        .collect()
}

fn has_image_rect(app: &mut App, rect: Rect) -> bool {
    app.world_mut()
        .query::<&ImageNode>()
        .iter(app.world())
        .any(|image| image.rect == Some(rect))
}

#[test]
fn native_cooldown_strip_keeps_groups_expires_spells_and_clears_on_disconnect() -> TestResult {
    let (mut app, _) = fixture()?;
    let (link, _, outbox) = crate::play::play_channel();
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .link = link;
    let group = || ActorCooldown {
        kind: ActorCooldownKind::Group,
        id: 2,
        expires_at_ms: 100100,
    };
    replace(
        &mut app,
        &outbox,
        1,
        100,
        vec![
            group(),
            ActorCooldown {
                kind: ActorCooldownKind::Spell,
                id: 71,
                expires_at_ms: 50100,
            },
        ],
    )?;
    // The old text projection has no icons or graphical timer fills.
    let entity = named(&mut app, "Cooldown group 2").ok_or("missing persistent group icon")?;
    assert!(named(&mut app, "Cooldown spell 71").is_some());
    let shares = dark_shares(&mut app);
    assert_eq!(shares.len(), 2);
    assert!(shares.iter().all(|share| *share > 0. && *share <= 100.));
    assert!(has_image_rect(&mut app, Rect::new(20., 20., 40., 40.)));
    // The groups, then the line, then the spells.
    let spell = named(&mut app, "Cooldown spell 71").ok_or("spell")?;
    let line = app
        .world_mut()
        .query_filtered::<Entity, With<cooldown::Line>>()
        .single(app.world())?;
    let strip = app.world().get::<ChildOf>(line).ok_or("strip")?.parent();
    let order = app.world().get::<Children>(strip).ok_or("order")?.to_vec();
    assert_eq!(order, [entity, line, spell]);
    // Confirmed replacements advance the clock without sleeps or local cast prediction.
    replace(&mut app, &outbox, 2, 50100, vec![group()])?;
    assert_eq!(named(&mut app, "Cooldown group 2"), Some(entity));
    assert!(
        dark_shares(&mut app)
            .iter()
            .any(|share| *share > 0. && *share <= 50.)
    );
    replace(&mut app, &outbox, 3, 100200, vec![])?;
    assert_eq!(named(&mut app, "Cooldown group 2"), Some(entity));
    assert!(named(&mut app, "Cooldown spell 71").is_none());
    assert!(matches!(dark_shares(&mut app).as_slice(), [share] if share.abs() < 0.01));
    // A group at rest is at half strength.
    assert!(
        app.world_mut()
            .query::<(&ImageNode, &ChildOf)>()
            .iter(app.world())
            .any(|(image, parent)| parent.parent() == entity && image.color.alpha() == 0.5)
    );
    assert!(has_image_rect(&mut app, Rect::new(20., 0., 40., 20.)));
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.settings.preferences.action_bar.cooldown_bar_enabled = false;
        owner
            .settings
            .sync_local_preferences(&owner.play.as_ref().ok_or("play")?.link);
    }
    app.update();
    assert!(named(&mut app, "Cooldown group 2").is_none());
    assert!(
        app.world_mut()
            .query_filtered::<&Node, With<CooldownLine>>()
            .iter(app.world())
            .all(|node| node.display == Display::None)
    );
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.settings.preferences.action_bar.cooldown_bar_enabled = true;
        owner.settings.preferences.action_bar.visible = false;
        owner
            .settings
            .sync_local_preferences(&owner.play.as_ref().ok_or("play")?.link);
    }
    app.update();
    assert!(named(&mut app, "Cooldown group 2").is_some());
    assert!(
        app.world_mut()
            .query_filtered::<&Node, With<BarRow>>()
            .iter(app.world())
            .all(|node| node.display == Display::None)
    );
    app.world_mut().non_send_mut::<HostOwner>().play = None;
    app.update();
    assert!(named(&mut app, "Cooldown group 2").is_none());
    Ok(())
}

#[test]
fn slot_timer_formats_follow_independent_settings() -> TestResult {
    let (mut app, _) = fixture()?;
    let (link, _, outbox) = crate::play::play_channel();
    assert!(link.spell_bar_bind(&["71".into(), "".into(), "".into(), "".into()]));
    let entry = oteryn_session::spell_catalog::SpellCatalogEntry {
        cast_index: 71,
        name: "Heal".into(),
        words: "exura".into(),
        level: 1,
        mana: 0,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    };
    crate::play::feature_0287_actor_spell_catalog::protocol::bevy_catalog_fixture(
        &outbox,
        oteryn_session::spell_catalog::encode_catalog(&[entry]).map_err(|e| format!("{e:?}"))?,
    )?;
    assert!(link.assign_bar_action(
        1,
        crate::play::BarAction::Spell {
            name: "Heal".into(),
            words: "exura".into(),
            aim: Default::default(),
        }
    ));
    assert!(link.assign_bar_action(
        2,
        crate::play::BarAction::Text {
            text: "exura".into(),
            send_automatically: true
        }
    ));
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .link = link;
    for (numbers, graphical) in [(true, false), (false, true)] {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.settings.preferences.action_bar.cooldown_numbers = numbers;
        owner.settings.preferences.action_bar.graphical_cooldown = graphical;
        owner
            .settings
            .sync_local_preferences(&owner.play.as_ref().ok_or("play")?.link);
        replace(
            &mut app,
            &outbox,
            if numbers { 1 } else { 2 },
            100,
            vec![ActorCooldown {
                kind: ActorCooldownKind::Spell,
                id: 71,
                expires_at_ms: 50100,
            }],
        )?;
        assert_eq!(
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .spell_slot_labels()[0]
                .contains(" ms"),
            numbers
        );
        let labels = app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .spell_slot_labels();
        assert_eq!(labels[1].contains(" ms"), numbers);
        assert_eq!(labels[2].contains(" ms"), numbers);
        let spoken = named(&mut app, "Action slot 3 cooldown").ok_or("spoken spell timer")?;
        assert_eq!(
            app.world().get::<Node>(spoken).ok_or("overlay")?.display != Display::None,
            graphical
        );
        let saved = named(&mut app, "Action slot 2 cooldown").ok_or("saved slot timer")?;
        assert_eq!(
            app.world()
                .get::<Node>(saved)
                .ok_or("saved overlay")?
                .display
                != Display::None,
            graphical
        );
        // The seconds stand in the middle of the slot.
        assert_eq!(
            app.world_mut()
                .query::<(&SlotSeconds, &Text)>()
                .iter(app.world())
                .any(|(slot, text)| slot.0 == 0 && text.0 == "50s"),
            numbers
        );
        let overlay = named(&mut app, "Action slot 1 cooldown").ok_or("slot timer")?;
        let node = app.world().get::<Node>(overlay).ok_or("overlay node")?;
        assert_eq!(node.display != Display::None, graphical);
        if graphical {
            assert_eq!(node.height, percent(100.));
            let share = app
                .world()
                .get::<BackgroundGradient>(overlay)
                .and_then(cooldown::swept)
                .ok_or("the sweep")?;
            assert!(share > 0. && share <= 100.);
        }
    }
    Ok(())
}

#[test]
fn cooldown_strip_progress_survives_snapshot_replacement()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(cooldown_strip_from_wire())
        })?
        .join()
        .map_err(|_| "cooldown strip thread failed")?
}

async fn cooldown_strip_from_wire() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use oteryn_protocol_oteryn::{
        self as wire, presentation as cooldown, world_spatial_entities as entities,
    };
    use oteryn_session::{Admission, Session, read_frame, write_frame};
    use std::time::Duration;

    let (mut app, _) = fixture().map_err(|error| error.to_string())?;
    let (link, _, outbox) = crate::play::play_channel();
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .link = link;

    let caps = &[
        entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
        cooldown::CAPABILITY_PRESENTATION_V1,
        cooldown::CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1,
    ];
    let id = |marker| {
        let mut id = [marker; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        id
    };
    let deadline = Duration::from_secs(3);
    let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
        game_session_id: wire::GameSessionId::decode(&id(1))?,
        world_id: wire::WorldId::decode(&id(2))?,
        channel_id: wire::ChannelId::decode(&id(3))?,
        connection_generation: 1,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: caps,
    })?;
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let spatial =
        entities::encode_world_spatial_entities_snapshot(&entities::WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: position,
            own_identity: id(4),
            entities: vec![entities::WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: entities::EntityKind::Player,
                entity: entities::EntityRef {
                    identity: id(4),
                    generation: 1,
                },
                position,
                detail: entities::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        })
        .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let payload = |server_now_ms, entries| {
        cooldown::encode_actor_cooldowns(&ActorCooldowns {
            server_now_ms,
            rtt_ms: None,
            entries,
        })
        .map_err(|error| format!("{error:?}"))
    };
    let cooldown_domain = |payload, revision| wire::DomainSnapshot {
        domain_id: cooldown::STATE_DOMAIN_ACTOR_COOLDOWNS,
        snapshot_type: cooldown::SNAPSHOT_TYPE_ACTOR_COOLDOWNS_V1,
        revision,
        payload,
    };
    let initial_cooldowns = payload(0, vec![])?;
    let initial = wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
        &[
            wire::DomainSnapshot {
                domain_id: wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 0,
                snapshot_type: entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: wire::world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 0,
                snapshot_type: wire::world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: cooldown::STATE_DOMAIN_WORLD_PRESENTATION,
                snapshot_type: cooldown::SNAPSHOT_TYPE_WORLD_PRESENTATION_V1,
                revision: 0,
                payload: &cooldown::encode_presentation_snapshot(),
            },
            cooldown_domain(&initial_cooldowns, 0),
        ],
    )?;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, joined) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"grant",
                client_build_id: "native-cooldown-test",
                supported_capabilities: caps,
                deadline,
            }
        ),
        tokio::time::timeout(deadline, async {
            read_frame(&mut peer).await?;
            write_frame(&mut peer, &accepted).await?;
            for frame in initial {
                write_frame(&mut peer, &frame).await?;
            }
            Ok::<(), oteryn_session::SessionError>(())
        }),
    );
    joined??;
    let mut session = session?;

    let group = |expires_at_ms| ActorCooldown {
        kind: ActorCooldownKind::Group,
        id: 2,
        expires_at_ms,
    };
    let duration_ms = 100_000;
    let sparse = wire::encode_state_delta(
        1,
        1,
        cooldown::STATE_DOMAIN_ACTOR_COOLDOWNS,
        0,
        1,
        cooldown::DELTA_TYPE_ACTOR_COOLDOWNS_SPARSE_V1,
        &payload(0, vec![group(duration_ms)])?,
    )?;
    write_frame(&mut peer, &sparse).await?;
    let events = session.wait_for_events(deadline).await?;
    render_events(&mut app, &outbox, events).map_err(|error| error.to_string())?;
    let icon =
        named(&mut app, "Cooldown group 2").ok_or("sparse update did not create group icon")?;
    assert!(matches!(dark_shares(&mut app).as_slice(), [share] if (98. ..=100.).contains(share)));

    let server_started_ms = 1_000_000;
    let absolute = payload(
        server_started_ms + duration_ms / 2,
        vec![group(server_started_ms + duration_ms)],
    )?;
    // The replacement carries the same domain revision and the same running cooldown.
    for frame in wire::encode_single_chunk_snapshot(1, 2, 2, &[cooldown_domain(&absolute, 1)])? {
        write_frame(&mut peer, &frame).await?;
    }
    let events = session.wait_for_events(deadline).await?;
    render_events(&mut app, &outbox, events).map_err(|error| error.to_string())?;
    assert_eq!(named(&mut app, "Cooldown group 2"), Some(icon));
    let fills = dark_shares(&mut app);
    assert!(
        matches!(fills.as_slice(), [share] if (47.9..=50.1).contains(share)),
        "expected half of the original cooldown, got {fills:?}",
    );
    Ok(())
}
