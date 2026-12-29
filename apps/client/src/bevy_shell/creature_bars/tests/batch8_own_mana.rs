//! The blue mana bar under the player's health bar, from the server's vitals frames.
use super::*;
use crate::play::{
    feature_0011_world_interaction::protocol::use_receipts::{
        Error, admit, admit_item_peer,
        served_view::{debug, on_large_stack},
    },
    run_session,
};
use oteryn_client_runtime::ClientRuntime;
use oteryn_protocol_oteryn::{self as wire, actor_spell, item_view::CharacterInventory};
use oteryn_session::ActorVitals;
use std::time::Duration;

/// Items, entities and vitals.
const CAPS: &[u32] = &[4, 6, 15];
/// The last sequence that the server used for the join.
const JOINED: u64 = 40;
const LIMIT: Duration = Duration::from_secs(10);
/// The outer width of a bar with its black frame, and the width of the full gauge inside it.
const BAR_PX: f32 = 31.;
const GAUGE_PX: f32 = 29.;

#[test]
fn the_mana_bar_is_as_wide_as_the_mana_the_server_sent() -> Result<(), Error> {
    fn scenario() -> Result<(), Error> {
        let runtime = ClientRuntime::new()?;
        let view = PlayView::new(TileCoord::new(100, 100), 7, &[]).map_err(debug)?;
        let (mut peer, view, link) = runtime.block_on(async {
            let (client, mut peer) = tokio::io::duplex(64 * 1024);
            let items = CharacterInventory::default();
            let (session, admitted) = tokio::join!(
                admit(client, CAPS),
                admit_item_peer(&mut peer, CAPS, &items, None)
            );
            admitted?;
            let session = session?;
            let view = view.with_join_scene(&session).map_err(debug)?;
            let (link, commands, outbox) = play_channel();
            tokio::spawn(run_session(session, commands, outbox));
            Ok::<_, Error>((peer, view, link))
        })??;
        let mut host = HostOwner::new(None).map_err(|error| error.to_string())?;
        host.play = Some(ActivePlay { view, link });
        let mut app = App::new();
        app.insert_non_send(host);
        install(&mut app);
        app.update();
        let mana_strips = |app: &App| -> Vec<Strip> {
            let drawn = &app.world().resource::<Batch>().drawn;
            drawn.iter().filter(|strip| strip.mana).copied().collect()
        };
        assert!(mana_strips(&app).is_empty(), "no mana was sent yet");

        for (revision, mana, max_mana) in [(0, 60, 60), (1, 45, 60), (2, 45, 90), (3, 0, 90)] {
            let vitals = ActorVitals {
                health: 100,
                max_health: 100,
                mana,
                max_mana,
                ..Default::default()
            };
            let frame = wire::encode_state_delta(
                1,
                JOINED + 1 + revision,
                actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                revision,
                revision + 1,
                actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
                &actor_spell::encode_actor_vitals(&vitals).map_err(debug)?,
            )?;
            runtime.block_on(oteryn_session::write_frame(&mut peer, &frame))??;
            {
                let mut host = app.world_mut().non_send_mut::<HostOwner>();
                let play = host.play.as_mut().ok_or("play")?;
                let ticks = async {
                    while play.link.actor_vitals() != Some(vitals) {
                        play.view.tick(&play.link).map_err(debug)?;
                        tokio::task::yield_now().await;
                    }
                    Ok::<_, Error>(())
                };
                runtime
                    .block_on(async { tokio::time::timeout(LIMIT, ticks).await })?
                    .map_err(|_| "the vitals never came")??;
            }
            app.update();
            let when = format!("with {mana} of {max_mana} mana");
            let mana_strips = mana_strips(&app);
            let [frame, gauge] = mana_strips.as_slice() else {
                return Err(format!("{} mana strips {when}", mana_strips.len()).into());
            };
            let drawn = &app.world().resource::<Batch>().drawn;
            let health = drawn.iter().find(|strip| !strip.mana).ok_or("health bar")?;
            assert_eq!(
                frame.at,
                health.at + Vec2::Y * 3.,
                "under the health {when}"
            );
            assert_eq!(frame.dimensions, Vec2::new(BAR_PX, 4.));
            assert_eq!(frame.color, Color::BLACK);
            assert_eq!(gauge.at, frame.at + Vec2::ONE);
            assert_eq!(gauge.dimensions.y, 2.);
            assert_eq!(gauge.color, Color::srgb_u8(0, 0, 255));
            let width = GAUGE_PX * mana as f32 / max_mana as f32;
            assert!(
                (gauge.dimensions.x - width).abs() < 0.001,
                "{} px wide {when}",
                gauge.dimensions.x
            );
        }
        Ok(())
    }
    on_large_stack(scenario)
}
