use super::*;
use crate::bevy_shell::owner::{ActivePlay, HostOwner};
use crate::play::{PlayView, play_channel};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
};

#[test]
fn otc_textmsg_bevy_health_bars_follow_visible_actors_and_settings()
-> Result<(), Box<dyn std::error::Error>> {
    let mut host = HostOwner::new(None)?;
    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    let name = oteryn_session::EntityDisplayName::new("Visible actor")
        .map_err(|error| format!("{error:?}"))?;
    let entity = |id, kind, floor, x| WorldSpatialEntity {
        motion: None,
        entity: EntityRef {
            identity: [id; 16],
            generation: 1,
        },
        kind,
        position: ActorPosition { x, y: 100, floor },
        display_name: Some(name),
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 60,
        },
    };
    let entities = vec![
        entity(1, EntityKind::Creature, 7, 100),
        entity(2, EntityKind::Player, 7, 101),
        entity(3, EntityKind::Npc, 7, 102),
        entity(4, EntityKind::Creature, 6, 100),
        entity(5, EntityKind::Creature, 7, 1000),
    ];
    view = view.with_entities(entities.clone())?;
    view.set_presentations(
        entities
            .into_iter()
            .map(|entity| oteryn_session::VisibleAppearance {
                entity,
                look: None,
                light: None,
                forge_stacks: None,
            })
            .collect(),
    )?;
    assert_eq!(view.scene().name_count(), 3);
    host.play = Some(ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host);
    install(&mut app);
    app.update();
    let bars = app
        .world_mut()
        .query::<(&CreatureBar, &Sprite, &Transform)>()
        .iter(app.world())
        .map(|(_, sprite, transform)| (sprite.color, transform.translation.z))
        .collect::<Vec<_>>();
    assert_eq!(
        bars.len(),
        6,
        "three actors each have a black track and coloured fill"
    );
    assert_eq!(
        bars.iter()
            .filter(|(colour, _)| *colour == Color::srgb_u8(161, 161, 0))
            .count(),
        3
    );
    outbox.bevy_hud_fixture(
        &[],
        Some(oteryn_session::ActorVitals {
            health: 25,
            max_health: 100,
            mana: 25,
            max_mana: 50,
            ..Default::default()
        }),
    );
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let play = host.play.as_mut().ok_or("play")?;
        play.view.tick(&play.link).map_err(|_| "tick")?;
    }
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&CreatureBar>()
            .iter(app.world())
            .count(),
        8,
        "own vitals also produce a bar"
    );
    for (player, others, expected) in [(true, false, 2), (false, true, 6), (true, true, 8)] {
        {
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            host.settings.preferences.hud_bars = player;
            let mut saved = serde_json::to_value(&host.settings.preferences)?;
            saved["hud_other_health"] = others.into();
            host.settings.preferences = serde_json::from_value(saved)?;
        }
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&CreatureBar>()
                .iter(app.world())
                .count(),
            expected
        );
    }
    assert!(
        app.world_mut()
            .query::<&Sprite>()
            .iter(app.world())
            .any(|sprite| sprite.color == Color::srgb_u8(0, 0, 255)
                && sprite.custom_size.is_some_and(|size| size.x > 0.)),
        "own mana draws a blue fill"
    );
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .creature_bars = false;
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&CreatureBar>()
            .iter(app.world())
            .count(),
        0
    );
    Ok(())
}

#[test]
fn otc_textmsg_health_colour_thresholds() {
    for (percent, expected) in [
        (100, [0, 188, 0]),
        (93, [0, 188, 0]),
        (92, [80, 161, 80]),
        (61, [80, 161, 80]),
        (60, [161, 161, 0]),
        (31, [161, 161, 0]),
        (30, [191, 10, 10]),
        (9, [191, 10, 10]),
        (8, [145, 15, 15]),
        (4, [145, 15, 15]),
        (3, [133, 12, 12]),
        (0, [133, 12, 12]),
    ] {
        assert_eq!(super::health_rgb(percent), expected, "{percent}%");
    }
}

#[test]
fn reused_actor_id_after_reconnect_keeps_only_new_generation_marks_and_bar()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L12-186
    let (link, _commands, outbox) = play_channel();
    let actor = |generation, health| -> Result<WorldSpatialEntity, Box<dyn std::error::Error>> {
        Ok(WorldSpatialEntity {
            entity: EntityRef {
                identity: [7; 16],
                generation,
            },
            position: ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
            kind: EntityKind::Creature,
            motion: None,
            display_name: Some(
                oteryn_session::EntityDisplayName::new(if generation == 1 {
                    "Old actor"
                } else {
                    "New actor"
                })
                .map_err(|e| format!("{e:?}"))?,
            ),
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: generation as u32,
                health_percent: health,
            },
        })
    };
    let old = actor(1, 10)?;
    let new = actor(2, 90)?;
    outbox.battle_publish(None, Some(7), std::slice::from_ref(&old));
    outbox.battle_publish(None, Some(7), std::slice::from_ref(&new));
    outbox.battle_marks_fixture(old.entity);
    let rows = link.battle_panel().rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].entity, new.entity);
    assert_eq!(
        rows[0].display_name.as_ref().map(|name| name.as_str()),
        Some(Ok("New actor"))
    );
    assert!(matches!(
        rows[0].detail,
        EntityDetail::Actor {
            health_percent: 90,
            ..
        }
    ));
    Ok(())
}
