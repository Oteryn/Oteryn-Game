use super::*;
use crate::play::{PlayView, play_channel};
type Result = std::result::Result<(), Box<dyn std::error::Error>>;

#[test]
fn shared_logout_cancel_duplicate_and_stale_confirm_reach_existing_queue() -> Result {
    // Test-only play fixture; shipping admission still comes exclusively from Reentry.
    let mut host = HostOwner::new(None)?;
    let (link, mut commands, _events) = play_channel();
    host.play = Some(super::super::owner::ActivePlay {
        view: PlayView::new(TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    host.phase = Phase::Playing;
    host.request_logout_confirmation();
    let first = host.dialogs.pending.as_ref().ok_or("confirmation")?.id;
    assert!(host.choose_dialog(first, Choice::Cancel));
    assert!(!host.dialogs.active());
    assert!(commands.try_recv().is_err());
    host.request_logout_confirmation();
    let second = host
        .dialogs
        .pending
        .as_ref()
        .ok_or("second confirmation")?
        .id;
    assert!(!host.choose_dialog(first, Choice::Logout));
    assert!(
        host.dialogs.active(),
        "late click must not dismiss a newer dialog"
    );
    assert!(host.choose_dialog(second, Choice::Logout));
    assert!(!host.choose_dialog(second, Choice::Logout));
    let play = host.play.as_mut().ok_or("play")?;
    play.view
        .tick(&play.link)
        .map_err(|end| format!("unexpected end {end:?}"))?;
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Logout
    ));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn previous_generation_and_wrong_context_target_cannot_dispatch() -> Result {
    let mut host = HostOwner::new(None)?;
    let (link, mut commands, _events) = play_channel();
    host.play = Some(super::super::owner::ActivePlay {
        view: PlayView::new(TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    host.phase = Phase::Playing;
    host.request_logout_confirmation();
    let request = host.dialogs.pending.as_mut().ok_or("confirmation")?;
    request.generation = request.generation.saturating_add(1);
    let id = request.id;
    assert!(!host.choose_dialog(id, Choice::Logout));
    let menu = Menu {
        tile: Some(TileCoord::new(i32::MAX, i32::MAX)),
        binding: None,
        target: oteryn_client_runtime::world_interaction::Target::Position(
            oteryn_session::ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
        ),
        entries: vec![(
            "Look",
            oteryn_client_runtime::world_interaction::Action::Look,
        )],
        item: None,
    };
    host.dialogs.open(
        host.generation(),
        Content::Context {
            menu: Some(Box::new(menu)),
            party: None,
            inspection: None,
            report: None,
            trade: None,
            browse: None,
            marker: None,
            npc: None,
            player: None,
            attack: None,
            follow: None,
        },
    );
    let id = host.dialogs.pending.as_ref().ok_or("context")?.id;
    assert!(!host.choose_dialog(id, Choice::Context(0)));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn context_menu_follows_tibia_order_with_shortcuts_and_uses_a_bed() -> Result {
    use oteryn_client_runtime::world_interaction::{
        Action, Target, world_object::WorldObjectTarget,
    };
    let tile = TileCoord::new(100, 100);
    let menu = Menu {
        tile: Some(tile),
        binding: None,
        target: Target::Object(WorldObjectTarget {
            placement: vec![1; 40],
            expected_revision: 0,
        }),
        entries: vec![
            ("Look", Action::Look),
            ("Use", Action::Use),
            ("Open", Action::Open),
            ("Bed", Action::BedInteract),
        ],
        item: None,
    };
    let content = Content::Context {
        menu: Some(Box::new(menu)),
        party: None,
        inspection: None,
        report: None,
        trade: None,
        browse: Some((tile, 0)),
        marker: None,
        npc: None,
        player: Some("Bryn".into()),
        follow: None,
        attack: Some(Box::new(AttackChoice {
            target: oteryn_session::EntityRef {
                identity: [1; 16],
                generation: 1,
            },
            attacking: false,
        })),
    };
    let items = projection::context_items(&content, true, None);
    let rows: Vec<String> = items
        .iter()
        .map(|(item, _)| match item {
            super::popup::Item::Entry {
                label, shortcut, ..
            } => shortcut.map_or_else(|| label.clone(), |key| format!("{label}\t{key}")),
            super::popup::Item::Separator => "-".into(),
        })
        .collect();
    assert_eq!(
        rows,
        [
            "Attack\tAlt",
            "Look\tShift",
            "Use\tCtrl",
            "Open\tCtrl",
            "Bed",
            "-",
            "Rotate",
            "Browse Field",
            "-",
            "Message to Bryn",
            "Add to VIP list",
            "Ignore Bryn",
            "-",
            "Copy Name",
        ]
    );
    // Plain Use stays reachable on a bed, and the bed action keeps its own row.
    assert!(matches!(items[2].1, Choice::Context(1)));
    assert!(matches!(items[4].1, Choice::Context(3)));
    assert!(matches!(items[0].1, Choice::Attack));
    let Content::Context { menu, .. } = &content else {
        return Err("context".into());
    };
    let current = Content::Context {
        menu: menu.clone(),
        party: None,
        inspection: None,
        report: None,
        trade: None,
        browse: None,
        marker: None,
        npc: None,
        player: None,
        follow: None,
        attack: Some(Box::new(AttackChoice {
            target: oteryn_session::EntityRef {
                identity: [1; 16],
                generation: 1,
            },
            attacking: true,
        })),
    };
    let rows = projection::context_items(&current, false, None);
    assert!(matches!(
        &rows[0].0,
        super::popup::Item::Entry { label, .. } if label == "Stop Attack"
    ));
    Ok(())
}

#[test]
fn context_attack_follows_the_moved_creature_and_rejects_a_changed_combat_state() -> Result {
    use oteryn_session::{
        ActorCombatState, ActorPosition, EntityDetail, EntityKind, EntityRef, FightModes,
        StepDirection, WorldSpatialEntity,
    };

    let own = TileCoord::new(100, 100);
    let tile = TileCoord::new(101, 100);
    let creature = WorldSpatialEntity {
        entity: EntityRef {
            identity: [3; 16],
            generation: 1,
        },
        kind: EntityKind::Creature,
        position: ActorPosition {
            x: tile.x,
            y: tile.y,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
        motion: None,
        display_name: None,
    };
    for attacking in [false, true] {
        let mut host = HostOwner::new(None)?;
        let (link, mut commands, outbox) = play_channel();
        outbox.bevy_world_look_selected();
        let combat = attacking.then_some(ActorCombatState {
            target: Some(creature.entity),
            modes: FightModes::DEFAULT,
            in_fight: true,
        });
        outbox.battle_publish(combat, Some(7), std::slice::from_ref(&creature));
        host.play = Some(super::super::owner::ActivePlay {
            view: PlayView::new(own, 7, &[])?.with_entities(vec![creature])?,
            link,
        });
        host.phase = Phase::Playing;
        host.request_world_context(tile);
        let request = host.dialogs.pending.as_ref().ok_or("attack menu")?;
        assert!(matches!(
            request.content,
            Content::Context {
                attack: Some(_),
                ..
            }
        ));
        let id = request.id;
        if attacking {
            outbox.battle_publish(None, Some(7), std::slice::from_ref(&creature));
        } else {
            let mut moved = creature;
            moved.position.x += 1;
            let mut replacement = creature;
            replacement.kind = EntityKind::Player;
            replacement.entity.identity = [4; 16];
            host.play.as_mut().ok_or("play")?.view =
                PlayView::new(own, 7, &[])?.with_entities(vec![moved, replacement])?;
        }
        // The menu acts on the creature, wherever it stands, and never on the one in its place.
        assert_eq!(host.choose_dialog(id, Choice::Attack), !attacking);
        if !attacking {
            assert!(matches!(
                commands.try_recv()?,
                crate::combat_input::PlayCommand::Combat(
                    crate::combat_input::CombatCommand::Attack(target)
                ) if target == creature.entity
            ));
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn gameplay_dialogs_use_the_bundled_font_in_installed_client() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .insert_resource(crate::bevy_shell::BuiltInFont)
        .add_systems(Startup, setup);
    app.update();
    assert_eq!(app.world().resource::<Skin>().font, Handle::default());
}

// Allow the worker to publish the next combat report exactly after menu validation.
thread_local! {
    static AFTER_ATTACK_VALIDATION: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = std::cell::RefCell::new(None);
}

pub(super) fn publish_after_attack_validation() {
    if let Some(publish) = AFTER_ATTACK_VALIDATION.take() {
        publish();
    }
}

#[test]
fn context_stop_refuses_an_opponent_published_after_validation() -> Result {
    use oteryn_session::{
        ActorCombatState, ActorPosition, EntityDetail, EntityKind, EntityRef, FightModes,
        StepDirection, WorldSpatialEntity,
    };
    let mut host = HostOwner::new(None)?;
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_world_look_selected();
    let tile = TileCoord::new(101, 100);
    let creature = |tag, x| WorldSpatialEntity {
        entity: EntityRef {
            identity: [tag; 16],
            generation: 1,
        },
        kind: EntityKind::Creature,
        position: ActorPosition {
            x,
            y: tile.y,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
        motion: None,
        display_name: None,
    };
    let creatures = [creature(3, tile.x), creature(4, tile.x + 1)];
    let combat = |target| {
        Some(ActorCombatState {
            target: Some(target),
            modes: FightModes::DEFAULT,
            in_fight: true,
        })
    };
    outbox.battle_publish(combat(creatures[0].entity), Some(7), &creatures);
    host.play = Some(super::super::owner::ActivePlay {
        view: PlayView::new(TileCoord::new(100, 100), 7, &[])?.with_entities(creatures.to_vec())?,
        link,
    });
    host.phase = Phase::Playing;
    host.request_world_context(tile);
    let id = host.dialogs.pending.as_ref().ok_or("attack menu")?.id;
    AFTER_ATTACK_VALIDATION.set(Some(Box::new(move || {
        outbox.battle_publish(combat(creatures[1].entity), Some(7), &creatures);
    })));
    let submitted = host.choose_dialog(id, Choice::Attack);
    assert!(AFTER_ATTACK_VALIDATION.take().is_none());
    assert!(!submitted);
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn stalled_logout_offers_a_local_disconnect_after_confirmation() -> Result {
    let mut host = HostOwner::new(None)?;
    let (link, mut commands, _) = play_channel();
    host.play = Some(super::super::owner::ActivePlay {
        view: PlayView::new(TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    host.phase = Phase::Playing;
    let now = std::time::Instant::now();
    host.play.as_ref().ok_or("play")?.link.request_logout();
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Logout
    ));
    host.request_logout_confirmation_at(now + std::time::Duration::from_secs(10));
    let id = host
        .dialogs
        .pending
        .as_ref()
        .ok_or("force confirmation")?
        .id;
    assert!(host.choose_dialog(id, Choice::ForceLogout));
    assert!(host.play.is_none());
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn force_logout_on_a_stalled_logout_closes_the_server_transport() -> Result {
    let mut host = HostOwner::new(None)?;
    let (link, mut commands, _) = play_channel();
    host.play = Some(super::super::owner::ActivePlay {
        view: PlayView::new(TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    host.phase = Phase::Playing;
    let traffic = std::sync::Arc::new(crate::traffic::Traffic::default());
    let mut stream = crate::traffic::Counting::new(&b"welcome"[..], traffic.clone());
    let mut received = [0; 7];
    tokio::runtime::Builder::new_current_thread()
        .build()?
        .block_on(tokio::io::AsyncReadExt::read_exact(
            &mut stream,
            &mut received,
        ))?;
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    let (client, mut server) = tokio::io::duplex(64);
    let task = runtime.spawn(async move {
        let _client = client;
        std::future::pending::<()>().await;
    });
    let link = &host.play.as_ref().ok_or("play")?.link;
    link.set_session_task(task.abort_handle());
    link.set_traffic(traffic);
    host.request_logout_confirmation_at(
        std::time::Instant::now() + std::time::Duration::from_secs(10),
    );
    let id = host.dialogs.pending.as_ref().ok_or("confirmation")?.id;
    assert!(host.choose_dialog(id, Choice::ForceLogout));
    assert!(host.play.is_none() && commands.try_recv().is_err());
    assert!(
        runtime
            .block_on(task)
            .is_err_and(|error| error.is_cancelled())
    );
    let mut byte = [0; 1];
    assert_eq!(
        runtime.block_on(tokio::io::AsyncReadExt::read(&mut server, &mut byte))?,
        0,
        "the server peer must observe transport closure"
    );
    Ok(())
}

#[test]
fn follow_from_map_tracks_the_opened_entity_generation() -> Result {
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
        target_move::{TargetMoveIntent, decode_target_move_intent},
    };

    let own = TileCoord::new(100, 100);
    let tile = TileCoord::new(101, 100);
    let creature = WorldSpatialEntity {
        entity: EntityRef {
            identity: [3; 16],
            generation: 1,
        },
        kind: EntityKind::Creature,
        position: ActorPosition {
            x: tile.x,
            y: tile.y,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
        motion: None,
        display_name: None,
    };
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_target_walk_selected();
    let mut host = HostOwner::new(None)?;
    host.play = Some(super::super::owner::ActivePlay {
        view: PlayView::new(own, 7, &[])?,
        link,
    });
    host.phase = Phase::Playing;

    let mut moved = creature;
    moved.position.x += 1;
    let mut reused = creature;
    reused.entity.generation += 1;
    for (after_open, should_follow) in [(Some(moved), true), (None, false), (Some(reused), false)] {
        host.play.as_mut().ok_or("play")?.view =
            PlayView::new(own, 7, &[])?.with_entities(vec![creature])?;
        host.request_world_context(tile);
        let request = host.dialogs.pending.as_ref().ok_or("creature context")?;
        let id = request.id;
        let items = projection::context_items(&request.content, false, None);
        assert!(
            items
                .iter()
                .any(|(_, choice)| matches!(choice, Choice::MarkTile))
        );
        let (_, choice) = items
            .into_iter()
            .find(|(_, choice)| matches!(choice, Choice::Follow))
            .ok_or("missing Follow row")?;

        host.play.as_mut().ok_or("play")?.view =
            PlayView::new(own, 7, &[])?.with_entities(after_open.into_iter().collect())?;
        assert_eq!(
            host.choose_dialog(id, choice),
            should_follow,
            "Follow must track movement and reject a missing or replaced generation"
        );
        if should_follow {
            let crate::combat_input::PlayCommand::ServerMechanic(command) = commands.try_recv()?
            else {
                return Err("expected follow command".into());
            };
            assert_eq!(
                decode_target_move_intent(&command.payload)
                    .map_err(|error| format!("{error:?}"))?,
                TargetMoveIntent::Follow(creature.entity)
            );
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn secondary_list_context_keeps_attack_for_the_unambiguous_creature() -> Result {
    secondary_context(true)
}
#[test]
fn secondary_list_context_can_attack_without_look() -> Result {
    secondary_context(false)
}
fn secondary_context(look: bool) -> Result {
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
    };

    let own = TileCoord::new(100, 100);
    let tile = TileCoord::new(101, 100);
    let creature = WorldSpatialEntity {
        entity: EntityRef {
            identity: [3; 16],
            generation: 1,
        },
        kind: EntityKind::Creature,
        position: ActorPosition {
            x: tile.x,
            y: tile.y,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
        motion: None,
        display_name: None,
    };
    let mut host = HostOwner::new(None)?;
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_target_walk_selected();
    if look {
        outbox.bevy_world_look_selected();
    }
    outbox.battle_publish(None, Some(7), &[creature]);
    let mut lists = vec![
        serde_json::from_value(serde_json::json!({"creatures":false}))?,
        serde_json::from_value(serde_json::json!({"name":"Monsters"}))?,
    ];
    link.sync_battle_lists(&mut lists, 0);
    assert!(link.filtered_battle_rows(0).is_empty());
    assert_eq!(link.filtered_battle_rows(1), [creature]);
    host.play = Some(super::super::owner::ActivePlay {
        view: PlayView::new(own, 7, &[])?.with_entities(vec![creature])?,
        link,
    });
    host.phase = Phase::Playing;
    host.request_creature_context(creature.entity);
    let request = host
        .dialogs
        .pending
        .as_ref()
        .ok_or("secondary list context")?;
    assert!(matches!(
        request.content,
        Content::Context {
            attack: Some(_),
            ..
        }
    ));
    let other = WorldSpatialEntity {
        entity: EntityRef {
            identity: [4; 16],
            generation: 1,
        },
        ..creature
    };
    outbox.battle_publish(None, Some(7), &[creature, other]);
    let play = host.play.as_mut().ok_or("play")?;
    play.view = PlayView::new(own, 7, &[])?.with_entities(vec![creature, other])?;
    for (from_map, target) in [
        (true, other.entity),
        (false, creature.entity),
        (false, other.entity),
    ] {
        use oteryn_session::target_move::{
            CAPABILITY_TARGET_MOVE_V1, COMMAND_TYPE_TARGET_MOVE_INTENT, TargetMoveIntent,
            decode_target_move_intent,
        };

        if from_map {
            host.request_world_context(tile);
        } else {
            host.request_creature_context(target);
        }
        let request = host.dialogs.pending.as_ref().ok_or("creature context")?;
        let (_, choice) = projection::context_items(&request.content, false, None)
            .into_iter()
            .find(|(item, _)| {
                matches!(item, super::popup::Item::Entry { label, .. } if label == "Follow")
            })
            .ok_or("missing Follow row")?;
        assert!(host.choose_dialog(request.id, choice));
        let crate::combat_input::PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
            return Err("expected follow command".into());
        };
        assert_eq!(command.capability, CAPABILITY_TARGET_MOVE_V1);
        assert_eq!(command.command_type, COMMAND_TYPE_TARGET_MOVE_INTENT);
        assert_eq!(
            decode_target_move_intent(&command.payload).map_err(|error| format!("{error:?}"))?,
            TargetMoveIntent::Follow(target)
        );
        assert!(commands.try_recv().is_err());
    }
    for selected in [creature.entity, other.entity] {
        host.request_creature_context(selected);
        let Some(Request {
            id,
            content:
                Content::Context {
                    attack: Some(attack),
                    ..
                },
            ..
        }) = &host.dialogs.pending
        else {
            return Err("stacked row missing attack".into());
        };
        assert_eq!(attack.target, selected);
        let id = *id;

        assert!(host.choose_dialog(id, Choice::Attack));
        assert!(
            matches!(commands.try_recv()?,crate::combat_input::PlayCommand::Combat(crate::combat_input::CombatCommand::Attack(id)) if id==selected)
        );
    }
    host.request_creature_context(creature.entity);
    let id = host.dialogs.pending.as_ref().ok_or("menu")?.id;
    AFTER_ATTACK_VALIDATION.set(Some(Box::new(move || {
        outbox.battle_publish(None, Some(7), &[other])
    })));
    assert!(
        !host.choose_dialog(id, Choice::Attack),
        "a removed row must not submit an attack"
    );
    assert!(AFTER_ATTACK_VALIDATION.take().is_none());
    assert!(commands.try_recv().is_err());
    Ok(())
}
