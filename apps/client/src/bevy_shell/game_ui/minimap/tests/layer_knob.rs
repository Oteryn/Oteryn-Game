use super::*;

#[test]
fn layer_knob_moves_with_every_floor() -> TestResult {
    knob_follows(false, |floor| px(f32::from(floor) * (TRACK - 5.) / 15.))?;
    // Beside the original floor strip the pointer moves four pixels a floor along the scale.
    knob_follows(true, |floor| px(44. + 4. * f32::from(floor)))
}

fn knob_follows(strip: bool, knob: fn(i16) -> Val) -> TestResult {
    let mut app = fixture()?;
    if strip {
        app.insert_resource(art::MapStrips {
            time: Some(default()),
            floors: Some(default()),
        });
        app.world_mut().resource_mut::<State>().generation = None;
        app.update();
    }
    let mut shown = |step: Option<&str>| -> Result<(i16, Val), Box<dyn std::error::Error>> {
        if let Some(step) = step {
            activate(&mut app, step)?;
        }
        app.update();
        let play = app.world().non_send::<HostOwner>();
        let floor = play.play.as_ref().ok_or("play")?.view.minimap_camera().2;
        let top = app
            .world_mut()
            .query_filtered::<&Node, With<LayerKnob>>()
            .single(app.world())?
            .top;
        Ok((floor, top))
    };
    let (floor, top) = shown(None)?;
    assert_eq!(top, knob(floor));
    let (deeper, top) = shown(Some("Floor down"))?;
    assert_eq!(deeper, floor + 1);
    assert_eq!(top, knob(deeper));
    Ok(())
}

#[test]
fn atlas_tracks_selected_floor_and_clock() -> TestResult {
    use super::super::strips::Strip;
    let mut app = fixture()?;
    app.insert_resource(art::MapStrips {
        time: Some(default()),
        floors: Some(default()),
    });
    app.world_mut().resource_mut::<State>().generation = None;
    app.update();
    let mut q = app.world_mut().query::<(&Strip, &ImageNode, &Node)>();
    assert_eq!(
        q.iter(app.world())
            .filter(|(s, _, n)| matches!(s, Strip::Day(_)) && n.display == Display::None)
            .count(),
        2
    );
    for (action, x) in [("Floor down", 112.), ("Floor up", 98.)] {
        activate(&mut app, action)?;
        assert!(
            q.iter(app.world())
                .any(|(s, i, _)| matches!(s, Strip::Floor) && i.rect.is_some_and(|r| r.min.x == x))
        );
    }
    for (minute, width) in [(1439, 30.), (0, 0.)] {
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .play
            .as_mut()
            .ok_or("play")?
            .view
            .apply_pushed(&crate::play::Pushed {
                world_clock: Some(oteryn_session::world_clock::WorldClock {
                    tibian_minute: minute,
                    light_level: 128,
                    light_color: 180,
                }),
                ..default()
            })?;
        app.update();
        assert!(
            q.iter(app.world())
                .any(|(s, _, n)| matches!(s, Strip::Day(true)) && n.width == px(width))
        );
    }
    Ok(())
}

#[test]
fn a_floor_below_zero_has_its_own_place_on_the_scale() -> TestResult {
    let mut app = fixture()?;
    let view = PlayView::new(oteryn_renderer::TileCoord::new(100, 200), -7, &[])?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view = view;
    app.update();
    let world = app.world_mut();
    let top = world
        .query_filtered::<&Node, With<LayerKnob>>()
        .single(world)?
        .top;
    assert_eq!(top, px(7. * (TRACK - 5.) / 15.));
    Ok(())
}
