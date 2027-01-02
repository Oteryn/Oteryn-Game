//! The harmony and serene rows of a monk under its mana bar.
use super::*;

#[test]
fn harmony_and_serene_hang_under_the_own_mana_bar() -> Result<(), Box<dyn std::error::Error>> {
    let mut host = HostOwner::new(None)?;
    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    host.play = Some(ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host);
    install(&mut app);
    for (harmony, serene) in [(3, true), (5, false), (0, false)] {
        outbox.bevy_hud_fixture(
            &[],
            Some(oteryn_session::ActorVitals {
                health: 100,
                max_health: 100,
                mana: 50,
                max_mana: 50,
                harmony,
                serene,
                ..Default::default()
            }),
        );
        {
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            let play = host.play.as_mut().ok_or("play")?;
            play.view.tick(&play.link).map_err(|_| "tick")?;
        }
        app.update();
        let drawn = &app.world().resource::<Batch>().drawn;
        let bar = drawn.first().ok_or("own bar")?.at;
        // Without any charge nothing tells the client that the character is a monk.
        if harmony == 0 {
            assert_eq!(drawn.len(), 4, "only health and mana");
            continue;
        }
        let [_, _, _, _, track, cells @ .., serene_track, serene_fill] = drawn.as_slice() else {
            return Err(format!("{} strips", drawn.len()).into());
        };
        assert_eq!(track.at, bar + Vec2::new(0., 6.));
        assert_eq!(track.dimensions, Vec2::new(31., 4.));
        assert_eq!(cells.len(), 5);
        for (index, cell) in cells.iter().enumerate() {
            let full = index < harmony as usize;
            assert_eq!(cell.at, bar + Vec2::new(1. + 6. * index as f32, 7.));
            assert_eq!(cell.dimensions, Vec2::new(5., 2.));
            let colour = if full {
                Color::srgb_u8(0xff, 0x98, 0x54)
            } else {
                Color::srgb_u8(64, 64, 64)
            };
            assert_eq!(cell.color, colour, "charge {index} of {harmony}");
        }
        assert_eq!(serene_track.at, bar + Vec2::new(9., 9.));
        assert_eq!(serene_track.dimensions, Vec2::new(13., 4.));
        assert_eq!(serene_fill.at, bar + Vec2::new(10., 10.));
        assert_eq!(serene_fill.dimensions, Vec2::new(11., 2.));
        let colour = if serene {
            Color::srgb_u8(0xd4, 0x37, 0xff)
        } else {
            Color::srgb_u8(64, 64, 64)
        };
        assert_eq!(serene_fill.color, colour);
        // What hangs beside the bars makes room for the rows.
        let host = app.world().non_send::<HostOwner>();
        let play = host.play.as_ref().ok_or("play")?;
        assert_eq!(play.view.scene().own_bar_rows, 3);
    }
    Ok(())
}
