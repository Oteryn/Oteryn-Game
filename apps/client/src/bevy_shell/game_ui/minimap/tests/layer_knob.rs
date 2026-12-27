use super::*;

#[test]
fn layer_knob_moves_with_every_floor() -> TestResult {
    let mut app = fixture()?;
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
    let knob = |floor: i16| px(f32::from(floor) * (TRACK - 5.) / 15.);
    let (floor, top) = shown(None)?;
    assert_eq!(top, knob(floor));
    let (deeper, top) = shown(Some("Floor down"))?;
    assert_eq!(deeper, floor + 1);
    assert_eq!(top, knob(deeper));
    Ok(())
}
