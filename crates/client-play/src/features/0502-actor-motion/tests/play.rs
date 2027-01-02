use super::*;
use oteryn_protocol_oteryn::{actor_motion::ActorMotion, world_spatial_entities as wire};

fn motion_view(forecast: u32) -> Result<PlayView, Box<dyn std::error::Error>> {
    let mut view = view()?;
    let entity = wire::WorldSpatialEntity {
        motion: Some(ActorMotion {
            prewalk_ms: [forecast; 8],
            ..ActorMotion::default()
        }),
        display_name: None,
        kind: wire::EntityKind::Player,
        entity: EntityRef {
            identity: [1; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: 100,
            y: 200,
            floor: 0,
        },
        detail: wire::EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    let snapshot = wire::WorldSpatialEntitiesSnapshot {
        content_generation: [0; 32],
        actor_position: entity.position,
        own_identity: entity.entity.identity,
        entities: vec![entity],
    };
    let fields = wire::EntityFields::selected(&[6, 13, 25, 502]);
    let payload = wire::encode_world_spatial_entities_snapshot_with_fields(
        &snapshot,
        fields,
        &wire::EntityLights::new(),
    )
    .map_err(|e| format!("{e:?}"))?;
    let (decoded, _) = wire::decode_world_spatial_entities_snapshot_with_fields(&payload, fields)
        .map_err(|e| format!("{e:?}"))?;
    view.set_own_identity(decoded.own_identity);
    view.set_presentations(vec![oteryn_session::VisibleAppearance {
        entity: decoded.entities[0],
        look: None,
        light: None,
        forge_stacks: None,
    }])?;
    Ok(view)
}

#[test]
fn actor_motion_prewalk_starts_before_reply_and_ack_does_not_restart()
-> Result<(), Box<dyn std::error::Error>> {
    let mut view = motion_view(300)?;
    view.arrow(StepDir::East);
    assert_eq!(view.send_step()?, Some(StepDir::East));
    assert_eq!(view.own(), TileCoord::new(101, 200));
    let started = view
        .walk_started()
        .ok_or("prewalk must begin before a reply")?;
    assert_eq!(view.walk_duration(), Some(Duration::from_millis(300)));
    let mut reply = moved_to(101, 200, 0);
    reply.step_wait_ms = 450;
    view.apply(&reply)?;
    assert_eq!(view.walk_started(), Some(started));
    assert_eq!(view.walk_duration(), Some(Duration::from_millis(450)));
    Ok(())
}

#[test]
fn actor_motion_prewalk_refusal_restores_origin_and_unknown_tile_waits()
-> Result<(), Box<dyn std::error::Error>> {
    let mut view = motion_view(300)?;
    view.arrow(StepDir::West);
    view.send_step()?;
    assert_eq!(view.own(), TileCoord::new(99, 200));
    let mut reply = moved_to(100, 200, 0);
    reply.disposition = StepDisposition::Blocked;
    reply.world_spatial_delta = None;
    view.apply(&reply)?;
    assert_eq!(view.own(), TileCoord::new(100, 200));
    assert_eq!(view.walk_started(), None);
    let mut unknown = motion_view(0)?;
    unknown.arrow(StepDir::East);
    unknown.send_step()?;
    assert_eq!(unknown.own(), TileCoord::new(100, 200));
    assert_eq!(unknown.walk_started(), None);
    Ok(())
}

#[test]
fn a_step_that_was_not_sent_is_drawn_at_its_origin() -> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, _outbox) = crate::play::play_channel();
    let mut view = motion_view(300)?;
    view.tick(&link).map_err(|_| "tick failed")?;
    let standing = *view.scene().view();
    assert!(link.try_ordered_step(StepDir::North));
    view.arrow(StepDir::East);
    view.tick(&link).map_err(|_| "tick failed")?;
    assert_eq!(view.own(), TileCoord::new(100, 200));
    assert_eq!(*view.scene().view(), standing);
    Ok(())
}

#[test]
fn actor_motion_pushed_origin_does_not_cancel_prediction_and_relocation_does()
-> Result<(), Box<dyn std::error::Error>> {
    let mut view = motion_view(300)?;
    view.arrow(StepDir::East);
    view.send_step()?;
    view.apply_pushed(&Pushed {
        own: Some(ActorPosition {
            x: 100,
            y: 200,
            floor: 0,
        }),
        ..Pushed::default()
    })?;
    assert_eq!(view.own(), TileCoord::new(101, 200));
    assert!(view.walk_started().is_some());
    view.apply_pushed(&Pushed {
        own: Some(ActorPosition {
            x: 99,
            y: 200,
            floor: 0,
        }),
        ..Pushed::default()
    })?;
    assert_eq!(view.own(), TileCoord::new(99, 200));
    assert_eq!(view.walk_started(), None);
    let mut replacement = motion_view(300)?;
    replacement.arrow(StepDir::East);
    replacement.send_step()?;
    replacement.apply_pushed(&Pushed {
        motion_reset: true,
        own: Some(ActorPosition {
            x: 100,
            y: 200,
            floor: 0,
        }),
        ..Pushed::default()
    })?;
    assert_eq!(replacement.own(), TileCoord::new(100, 200));
    assert_eq!(replacement.walk_started(), None);
    Ok(())
}

fn moving_npc(x: i32, translation_revision: u64) -> oteryn_session::VisibleAppearance {
    oteryn_session::VisibleAppearance {
        entity: oteryn_session::WorldSpatialEntity {
            motion: Some(oteryn_session::actor_motion::ActorMotion {
                translation_revision,
                step_duration_ms: 1000,
                ..Default::default()
            }),
            display_name: None,
            kind: oteryn_session::EntityKind::Npc,
            entity: EntityRef {
                identity: [8; 16],
                generation: 1,
            },
            position: ActorPosition {
                x,
                y: 200,
                floor: 0,
            },
            detail: oteryn_session::EntityDetail::Actor {
                direction: StepDirection::East,
                appearance_ref: 1,
                health_percent: 100,
            },
        },
        look: None,
        light: Some((4, 215)),
        forge_stacks: None,
    }
}

/// Half way through another actor's step its marks and its light are where it is drawn.
#[test]
fn marks_and_light_follow_a_walking_actor() -> Result<(), Box<dyn std::error::Error>> {
    let mut view = view()?;
    let mut preferences = view.preferences().clone();
    preferences.other_hud_enabled = true;
    preferences.hud_npc_icons = true;
    preferences.show_lights = true;
    view.set_preferences(preferences)?;
    let push = |view: &mut PlayView, entry: oteryn_session::VisibleAppearance| {
        view.apply_pushed(&Pushed {
            entities: Some(vec![entry.entity]),
            appearances: Some(vec![entry]),
            ..Pushed::default()
        })
    };
    let mark = |view: &PlayView| {
        view.scene()
            .sprites()
            .instances()
            .iter()
            .filter(|quad| quad.size == [2.; 2])
            .map(|quad| quad.position[0])
            .min_by(f32::total_cmp)
    };
    let light = |view: &PlayView| {
        view.scene()
            .sprites()
            .lighting
            .sources
            .iter()
            .find(|light| light.radius == 4. * view.scene().view().tile_px() as f32)
            .map(|light| light.position[0])
    };
    let start = std::time::Instant::now();
    push(&mut view, moving_npc(102, 1))?;
    view.project_presentation(start)?;
    let standing = (
        mark(&view).ok_or("standing mark")?,
        light(&view).ok_or("standing light")?,
    );
    push(&mut view, moving_npc(103, 2))?;
    view.project_presentation(start + Duration::from_millis(500))?;
    let entity = moving_npc(103, 2).entity.entity;
    let step = view.scene().view().tile_px() as f32 + view.scene().actor_offset(entity)[0];
    assert!(step > 0. && step < view.scene().view().tile_px() as f32);
    assert_eq!(mark(&view), Some(standing.0 + step));
    assert_eq!(light(&view), Some(standing.1 + step));
    Ok(())
}

/// The world scrolls under the walking player, so its light moves against the scroll.
#[test]
fn own_light_stays_on_the_player_while_the_world_scrolls() -> Result<(), Box<dyn std::error::Error>>
{
    let mut view = motion_view(300)?;
    let mut own = view.appearances[0].clone();
    own.light = Some((4, 215));
    view.set_presentations(vec![own])?;
    view.arrow(StepDir::East);
    view.send_step()?;
    let now = view.walk_started().ok_or("walk")? + Duration::from_millis(150);
    view.light_scene_at(now)?;
    let scroll = view.camera_offset(now).ok_or("scroll")?;
    assert!(scroll[0] > 0.);
    let scene = view.scene();
    let half = scene.view().tile_px() as f32 / 2.;
    let [x, y] = scene.view().tile_to_screen(view.own());
    let positions: Vec<_> = scene
        .sprites()
        .lighting
        .sources
        .iter()
        .map(|light| light.position)
        .collect();
    assert_eq!(positions, [[x + half - scroll[0], y + half - scroll[1]]]);
    Ok(())
}

/// One tick samples every moving actor once; a second full rebuild draws the same frame.
#[test]
fn a_tick_samples_a_moving_actor_without_rebuilding_terrain() -> Result<(), Box<dyn std::error::Error>> {
    let mut view = view()?;
    let (link, _commands, _outbox) = play_channel();
    view.set_presentations(vec![moving_npc(102, 1)])?;
    assert_eq!(view.tick(&link), Ok(()));
    let next = moving_npc(103, 2);
    let id = next.entity.entity;
    view.apply_pushed(&Pushed {
        entities: Some(vec![next.entity]),
        appearances: Some(vec![next]),
        ..Pushed::default()
    })?;
    let before = crate::play::feature_local_world_view::view::rebuilds();
    assert_eq!(view.tick(&link), Ok(()));
    assert_eq!(crate::play::feature_local_world_view::view::rebuilds() - before, 0);
    assert!(view.scene().actor_offset(id)[0] < 0.);
    Ok(())
}

/// A step the tick has sent and drawn, with no reply yet.
struct Sent {
    link: crate::play::PlayLink,
    _commands: tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
    outbox: crate::play::Outbox,
    /// The view drawn while standing.
    standing: oteryn_renderer::TileView,
    started: std::time::Instant,
    /// The camera scroll 150 ms into the step.
    scroll: [f32; 2],
}

fn glide_before_reply(
    view: &mut PlayView,
    direction: StepDir,
) -> Result<Sent, Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = crate::play::play_channel();
    view.tick(&link).map_err(|_| "tick failed")?;
    let standing = *view.scene().view();
    view.arrow(direction);
    view.tick(&link).map_err(|_| "tick failed")?;
    let sent = std::iter::from_fn(|| commands.try_recv().ok())
        .find_map(|command| link.fixture_step_command(command));
    assert_eq!(sent, Some(direction));
    let started = view.walk_started().ok_or("the step does not glide")?;
    let scroll = view
        .camera_offset(started + Duration::from_millis(150))
        .ok_or("the glide is over")?;
    assert_ne!(scroll, [0.; 2]);
    Ok(Sent {
        link,
        _commands: commands,
        outbox,
        standing,
        started,
        scroll,
    })
}

#[test]
fn an_arrow_step_glides_before_the_reply_and_the_reply_does_not_restart_it()
-> Result<(), Box<dyn std::error::Error>> {
    let mut view = motion_view(300)?;
    let sent = glide_before_reply(&mut view, StepDir::East)?;
    let ahead = *view.scene().view();
    assert_ne!(ahead, sent.standing);
    let mut reply = moved_to(101, 200, 0);
    reply.step_wait_ms = 300;
    sent.outbox.stepped(reply);
    view.tick(&sent.link).map_err(|_| "tick failed")?;
    assert_eq!(view.own(), TileCoord::new(101, 200));
    assert_eq!(*view.scene().view(), ahead);
    assert_eq!(view.walk_started(), Some(sent.started));
    assert_eq!(
        view.camera_offset(sent.started + Duration::from_millis(150)),
        Some(sent.scroll)
    );
    Ok(())
}

#[test]
fn a_refused_arrow_step_snaps_the_gliding_player_back() -> Result<(), Box<dyn std::error::Error>> {
    let mut view = motion_view(300)?;
    let sent = glide_before_reply(&mut view, StepDir::West)?;
    assert_eq!(view.own(), TileCoord::new(99, 200));
    let mut reply = moved_to(100, 200, 0);
    reply.disposition = StepDisposition::Blocked;
    reply.world_spatial_delta = None;
    sent.outbox.stepped(reply);
    view.tick(&sent.link).map_err(|_| "tick failed")?;
    assert_eq!(view.own(), TileCoord::new(100, 200));
    assert_eq!(*view.scene().view(), sent.standing);
    assert_eq!(
        view.camera_offset(sent.started + Duration::from_millis(150)),
        None
    );
    Ok(())
}

/// Two steps with a held key. The frame after the first one comes a little late, yet the camera
/// keeps its speed over the edge of the tile.
#[test]
fn a_held_walk_keeps_its_speed_from_tile_to_tile() -> Result<(), Box<dyn std::error::Error>> {
    let mut view = motion_view(300)?;
    view.arrow(StepDir::East);
    view.send_step()?;
    let first = view.walk_started().ok_or("no step")?;
    let edge = first + Duration::from_millis(300);
    for (late, start) in [
        (0, edge),
        (16, edge),
        (50, edge),
        // The player stood for a while, so the next step is a new walk.
        (51, edge + Duration::from_millis(51)),
        (900, edge + Duration::from_millis(900)),
    ] {
        let now = edge + Duration::from_millis(late);
        assert_eq!(view.step_start(now), start, "{late} ms after the step");
    }
    let early = edge - Duration::from_millis(1);
    assert_eq!(view.step_start(early), early);
    let standing = motion_view(300)?;
    assert_eq!(standing.step_start(edge), edge);
    Ok(())
}
