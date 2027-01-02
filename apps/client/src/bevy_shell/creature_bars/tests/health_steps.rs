//! The health bar over a creature that the server wounds step by step.
use super::*;
use crate::play::feature_0011_world_interaction::protocol::use_receipts::{
    Error,
    served_view::{OWN, Served, actor, on_large_stack},
};

/// The outer width of a bar with its black frame, and the width of the full gauge inside it.
const BAR_PX: f32 = 31.;
const GAUGE_PX: f32 = 29.;

#[test]
fn a_wounded_creature_shows_its_percent_in_width_and_colour() -> Result<(), Error> {
    fn scenario() -> Result<(), Error> {
        let spot = ActorPosition { x: 101, ..OWN };
        let (mut served, view, link) = Served::join(Vec::new(), OWN.floor)?;
        served.send_actors(
            OWN,
            vec![actor(5, EntityKind::Creature, spot, 100)],
            Vec::new(),
        )?;
        let mut host = HostOwner::new(None).map_err(|error| error.to_string())?;
        host.play = Some(ActivePlay { view, link });
        let mut app = App::new();
        app.insert_non_send(host);
        install(&mut app);
        let (green, light, yellow) = ([0, 188, 0], [80, 161, 80], [161, 161, 0]);
        let (red, dark, darkest) = ([191, 10, 10], [145, 15, 15], [133, 12, 12]);
        for (percent, [r, g, b]) in [
            (100, green),
            (93, green),
            (92, light),
            (61, light),
            (60, yellow),
            (31, yellow),
            (30, red),
            (9, red),
            (8, dark),
            (4, dark),
            (3, darkest),
            (1, darkest),
        ] {
            if percent < 100 {
                let wounded = actor(5, EntityKind::Creature, spot, percent);
                served.send_actors(OWN, Vec::new(), vec![wounded])?;
            }
            {
                let mut host = app.world_mut().non_send_mut::<HostOwner>();
                let play = host.play.as_mut().ok_or("play")?;
                served.tick_until("the wound", &mut play.view, &play.link, |view| {
                    view.creature_health_bars()
                        .iter()
                        .any(|bar| !bar.own && bar.health == percent)
                })?;
            }
            app.update();
            let drawn = &app.world().resource::<Batch>().drawn;
            // The player's own bar comes first, a frame and a gauge each.
            let [own_frame, own_gauge, frame, gauge] = drawn.as_slice() else {
                return Err(format!("{} strips at {percent} %", drawn.len()).into());
            };
            assert_eq!(own_gauge.dimensions, Vec2::new(GAUGE_PX, 2.));
            assert_eq!(own_gauge.color, Color::srgb_u8(0, 188, 0));
            assert_eq!(frame.dimensions, Vec2::new(BAR_PX, 4.));
            assert_eq!(frame.color, Color::BLACK);
            assert!(frame.at.x > own_frame.at.x + BAR_PX, "on the next tile");
            assert_eq!(gauge.at, frame.at + Vec2::ONE);
            assert_eq!(gauge.dimensions.y, 2.);
            let width = GAUGE_PX * f32::from(percent) / 100.;
            assert!(
                (gauge.dimensions.x - width).abs() < 0.001,
                "{} px wide at {percent} %",
                gauge.dimensions.x
            );
            assert_eq!(gauge.color, Color::srgb_u8(r, g, b), "at {percent} %");
        }
        Ok(())
    }
    on_large_stack(scenario)
}
