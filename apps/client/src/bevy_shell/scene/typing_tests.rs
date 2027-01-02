use super::*;
use oteryn_renderer::TileCoord;

#[path = "batch22_typing.rs"]
mod batch22_typing;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn typing_app() -> Result<(App, crate::play::Outbox), Box<dyn std::error::Error>> {
    use crate::play::{PlayView, play_channel};
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityDisplayName, EntityKind, EntityRef, StepDirection,
        VisibleAppearance, WorldSpatialEntity,
    };
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    view.set_presentations(vec![VisibleAppearance {
        entity: WorldSpatialEntity {
            motion: None,
            entity: EntityRef {
                identity: [7; 16],
                generation: 9,
            },
            kind: EntityKind::Player,
            position: ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
            display_name: Some(EntityDisplayName::new("Speaker").map_err(|e| format!("{e:?}"))?),
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        },
        look: None,
        light: None,
        forge_stacks: None,
    }])?;
    let (link, _, outbox) = play_channel();
    let mut host = HostOwner::new(None)?;
    host.play = Some(super::super::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<WorldViewport>()
        .insert_resource(super::typing::DrawTyping(true))
        .add_systems(Update, super::typing::project);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    Ok((app, outbox))
}

fn typing_update(outbox: &crate::play::Outbox, active: bool, generation: u64) -> TestResult {
    use oteryn_session::{AppliedDelta, ChatSpeaker, SessionEvent, player_typing::TypingUpdate};
    outbox.push(vec![SessionEvent::PlayerTyping(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: TypingUpdate {
            speaker: ChatSpeaker {
                identity: [7; 16],
                generation: std::num::NonZeroU64::new(generation).ok_or("generation")?,
            },
            typing: active,
        },
    })]);
    Ok(())
}

#[test]
fn typing_icon_drawn_for_active_indicator() -> TestResult {
    let (mut app, outbox) = typing_app()?;
    app.update();
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<super::typing::TypingDot>>()
            .iter(app.world())
            .count(),
        0
    );
    typing_update(&outbox, true, 9)?;
    app.update();
    let host = app.world().non_send::<HostOwner>();
    let scene = host.play.as_ref().ok_or("play")?.view.scene();
    let [x, y] = scene.view().tile_to_screen(TileCoord::new(100, 100));
    let half_tile = scene.view().tile_px() as f32 / 2.;
    let scene_size = Vec2::new(
        scene.view().viewport_px().0 as f32,
        scene.view().viewport_px().1 as f32,
    );
    let window = app
        .world_mut()
        .query_filtered::<&Window, With<PrimaryWindow>>()
        .single(app.world())?;
    let size = Vec2::new(
        window.physical_width() as f32,
        window.physical_height() as f32,
    );
    let offset = ((size - scene_size) * 0.5).floor();
    // The name is over the middle of the tile, so the dots start behind half of it.
    let half_name = 7. * 8. / 2.;
    let first = Vec2::new(x + half_tile + half_name + 2. + 1., y - 12. - 4. + 1.);
    let expected = Vec2::new(
        first.x + offset.x - size.x / 2.,
        size.y / 2. - first.y - offset.y,
    );
    let mut dots: Vec<_> = app
        .world_mut()
        .query_filtered::<(&Sprite, &Transform, &RenderLayers), With<super::typing::TypingDot>>()
        .iter(app.world())
        .map(|(s, t, l)| (s.custom_size, t.translation, l.clone()))
        .collect();
    dots.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    assert_eq!(dots.len(), 3);
    assert_eq!(dots[0].0, Some(Vec2::splat(2.)));
    assert_eq!(dots[0].1.truncate(), expected);
    assert_eq!(dots[0].2, RenderLayers::layer(1));
    assert_eq!(dots[2].1.x - dots[0].1.x, 6.);
    Ok(())
}

#[test]
fn nobody_is_seen_typing_by_default() -> TestResult {
    let (mut app, outbox) = typing_app()?;
    app.insert_resource(super::typing::DrawTyping::default());
    typing_update(&outbox, true, 9)?;
    app.update();
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<super::typing::TypingDot>>()
            .iter(app.world())
            .count(),
        0
    );
    Ok(())
}

#[test]
fn typing_icon_cleared() -> TestResult {
    let (mut app, outbox) = typing_app()?;
    for (active, generation, count) in [(true, 9, 3), (false, 9, 0), (true, 8, 0), (true, 9, 3)] {
        typing_update(&outbox, active, generation)?;
        app.update();
        assert_eq!(
            app.world_mut()
                .query_filtered::<Entity, With<super::typing::TypingDot>>()
                .iter(app.world())
                .count(),
            count
        );
    }
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view
        .set_presentations(Vec::new())?;
    app.update();
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<super::typing::TypingDot>>()
            .iter(app.world())
            .count(),
        0
    );
    app.world_mut().non_send_mut::<HostOwner>().play = None;
    app.update();
    Ok(())
}

/// The own name stays on the player while the world scrolls, and so do its dots.
#[test]
fn own_typing_dots_do_not_scroll_with_the_world() -> TestResult {
    let (mut app, outbox) = typing_app()?;
    typing_update(&outbox, true, 9)?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view
        .set_own_identity([7; 16]);
    let mut dots = |step: bool| -> Result<Vec<Vec3>, Box<dyn std::error::Error>> {
        if step {
            app.world_mut()
                .non_send_mut::<HostOwner>()
                .play
                .as_mut()
                .ok_or("play")?
                .view
                .apply(&super::tests::stepped_to(101, 60_000))?;
        }
        app.update();
        let mut dots: Vec<_> = app
            .world_mut()
            .query_filtered::<&Transform, With<super::typing::TypingDot>>()
            .iter(app.world())
            .map(|transform| transform.translation.with_z(0.))
            .collect();
        dots.sort_by(|a, b| a.x.total_cmp(&b.x));
        Ok(dots)
    };
    let standing = dots(false)?;
    assert_eq!(standing.len(), 3);
    assert_eq!(dots(true)?, standing);
    Ok(())
}
