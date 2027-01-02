//! The mana shield between the own health and mana bars.
use super::*;

#[test]
fn the_mana_shield_shrinks_between_the_own_health_and_mana_bars()
-> Result<(), Box<dyn std::error::Error>> {
    let mut host = HostOwner::new(None)?;
    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    host.play = Some(ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host);
    install(&mut app);
    outbox.bevy_hud_fixture(
        &[],
        Some(oteryn_session::ActorVitals {
            health: 100,
            max_health: 100,
            mana: 50,
            max_mana: 50,
            ..Default::default()
        }),
    );
    for (left, width) in [(300, Some(29.)), (100, Some(29. / 3.)), (0, None)] {
        outbox.bevy_mana_shield(left);
        {
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            let play = host.play.as_mut().ok_or("play")?;
            play.view.tick(&play.link).map_err(|_| "tick")?;
        }
        app.update();
        let drawn = &app.world().resource::<Batch>().drawn;
        let bar = drawn.first().ok_or("own bar")?.at;
        let Some(width) = width else {
            assert_eq!(drawn.len(), 4, "only health and mana");
            continue;
        };
        let [_, _, track, shield, mana, _] = drawn.as_slice() else {
            return Err(format!("{} strips", drawn.len()).into());
        };
        assert_eq!(track.at, bar + Vec2::new(0., 3.));
        assert_eq!(shield.color, Color::srgb_u8(128, 0, 128));
        assert!((shield.dimensions.x - width).abs() < 0.001, "{left} left");
        assert_eq!(mana.at, bar + Vec2::new(0., 6.));
    }
    Ok(())
}
